//! Optimization of lane-partitioned kernels.
//!
//! Every lane unit becomes part of a separately compiled function which may
//! run concurrently with units of other lanes; their order is derived later
//! from final memory effects. Only passes whose reasoning stays inside one
//! unit are applied. Combinational units use the sequential comb pipeline and
//! the per-unit late stages; program-wide identity aliasing is decided once
//! from the sequential kernel. FF units use the split-path evaluate and apply
//! pipelines, which never assume that a unit observes its own publication.

use super::*;
use crate::optimizer::passes::control_flow::{pass_branchify_mux, pass_guarded_region_sinking};
use celox_sir::LaneUnit;

fn run_lane_units(
    units: &mut Vec<LaneUnit<RegionedAbsoluteAddr>>,
    passes: &ExecutionUnitPassManager,
    options: &PassOptions,
) {
    if units.is_empty() {
        return;
    }
    let lanes = units.iter().map(|unit| unit.lane).collect::<Vec<_>>();
    let mut plain = std::mem::take(units)
        .into_iter()
        .map(|unit| unit.unit)
        .collect::<Vec<_>>();
    passes.run_parallel(&mut plain, options);
    *units = lanes
        .into_iter()
        .zip(plain)
        .map(|(lane, unit)| LaneUnit::new(lane, unit))
        .collect();
}

/// Run the per-unit pipelines over every partitioned kernel.
pub(super) fn optimize_parallel_units(
    program: &mut OptimizationContext<'_>,
    comb_passes: &ExecutionUnitPassManager,
    eval_only_passes: &ExecutionUnitPassManager,
    apply_passes: &ExecutionUnitPassManager,
    options: &PassOptions,
) {
    let Some(parallel) = program.sir.parallel.as_mut() else {
        return;
    };
    run_lane_units(&mut parallel.observe, comb_passes, options);
    for kernel in parallel.events.values_mut() {
        run_lane_units(&mut kernel.evaluations, eval_only_passes, options);
        run_lane_units(&mut kernel.applications, apply_passes, options);
    }
}

/// Let lane FF evaluations publish their next state directly.
///
/// A partitioned FF part is an evaluation, which stages its next state in
/// WORKING or sparse storage, and an application, which commits it to STABLE
/// after every unit that reads the old value. The two usually end up in
/// different tasks, so the per-function round-trip elimination of the
/// sequential kernel never sees them together, and every target pays for a
/// seed copy, a staged store and a publishing copy.
///
/// A target may instead be written to STABLE by its evaluation when the
/// evaluation followed by its application passes the sequential
/// round-trip elimination, which proves that the part itself never observes
/// the old value after writing the new one. No intervening unit may fail,
/// no later evaluation or other application may access the target, and
/// no other unit may touch its staged storage. Earlier readers in other
/// lanes stay correct because task ordering is derived from the final
/// memory effects, which now include the evaluation's STABLE write.
pub(super) fn publish_parallel_ff_directly(program: &mut OptimizationContext<'_>) {
    let Some(parallel) = program.sir.parallel.as_mut() else {
        return;
    };
    for kernel in parallel.events.values_mut() {
        publish_kernel_directly(kernel);
    }
}

fn publish_kernel_directly(kernel: &mut celox_sir::ParallelEventKernel<RegionedAbsoluteAddr>) {
    use crate::optimizer::pass_eliminate_working_round_trip::eliminate_working_round_trip;

    if kernel.evaluations.len() != kernel.applications.len() {
        return;
    }
    // Pair i crosses every later evaluation and every earlier application.
    // Any of them can end the event before i publishes, even without touching
    // its target. The sequential elimination checks the two endpoints itself.
    let can_fail = |lane: &LaneUnit<RegionedAbsoluteAddr>| {
        lane.unit.blocks.values().any(|block| {
            matches!(block.terminator, SIRTerminator::Error(_))
                || block.instructions.iter().any(SIRInstruction::may_fail)
        })
    };
    let first = kernel.evaluations.iter().rposition(can_fail).unwrap_or(0);
    let end = kernel
        .applications
        .iter()
        .position(can_fail)
        .map_or(kernel.applications.len(), |index| index + 1);
    if first >= end {
        return;
    }
    // A native kernel may access any state, so no unit's accesses are known.
    if kernel.units().any(|unit| {
        unit.unit
            .blocks
            .values()
            .flat_map(|block| &block.instructions)
            .any(|instruction| instruction.opaque_accessed_objects().is_none())
    }) {
        return;
    }
    let accessed = |unit: &ExecutionUnit<RegionedAbsoluteAddr>| {
        let mut objects = crate::HashSet::<AbsoluteAddr>::default();
        for instruction in unit.blocks.values().flat_map(|block| &block.instructions) {
            match instruction {
                SIRInstruction::Load(_, address, ..) | SIRInstruction::Store(address, ..) => {
                    objects.insert(address.absolute_addr());
                }
                SIRInstruction::Commit(source, destination, ..) => {
                    objects.insert(source.absolute_addr());
                    objects.insert(destination.absolute_addr());
                }
                // A call accesses the objects its effects list.
                other => objects.extend(
                    other
                        .opaque_accessed_objects()
                        .into_iter()
                        .flatten()
                        .map(RegionedAbsoluteAddr::absolute_addr),
                ),
            }
        }
        objects
    };
    let evaluation_objects = kernel
        .evaluations
        .iter()
        .map(|unit| accessed(&unit.unit))
        .collect::<Vec<_>>();
    let application_objects = kernel
        .applications
        .iter()
        .map(|unit| accessed(&unit.unit))
        .collect::<Vec<_>>();
    // Last evaluation, and number of applications, accessing each object.
    let mut last_evaluation = crate::HashMap::<AbsoluteAddr, usize>::default();
    for (index, objects) in evaluation_objects.iter().enumerate() {
        for &object in objects {
            last_evaluation.insert(object, index);
        }
    }
    let mut application_count = crate::HashMap::<AbsoluteAddr, usize>::default();
    for objects in &application_objects {
        for &object in objects {
            *application_count.entry(object).or_default() += 1;
        }
    }
    // Count pairs touching staged storage. The publishing application is
    // a user, but its evaluation may only read STABLE. A different pair
    // could have staged a sparse update that this application must flush.
    // A call keeps accessing the original storage even after a rewrite.
    let mut staged_pairs = crate::HashMap::<AbsoluteAddr, usize>::default();
    let mut called_staged = crate::HashSet::<AbsoluteAddr>::default();
    for (evaluation, application) in kernel.evaluations.iter().zip(&kernel.applications) {
        let mut staged = crate::HashSet::<AbsoluteAddr>::default();
        for instruction in evaluation
            .unit
            .blocks
            .values()
            .chain(application.unit.blocks.values())
            .flat_map(|block| &block.instructions)
        {
            let addresses = match instruction {
                SIRInstruction::Load(_, address, ..) | SIRInstruction::Store(address, ..) => {
                    [Some(address), None]
                }
                SIRInstruction::Commit(source, destination, ..) => {
                    [Some(source), Some(destination)]
                }
                other => {
                    called_staged.extend(
                        other
                            .opaque_accessed_objects()
                            .into_iter()
                            .flatten()
                            .filter(|address| {
                                matches!(address.region, WORKING_REGION | SPARSE_WORKING_REGION)
                            })
                            .map(RegionedAbsoluteAddr::absolute_addr),
                    );
                    [None, None]
                }
            };
            for address in addresses.into_iter().flatten() {
                if matches!(address.region, WORKING_REGION | SPARSE_WORKING_REGION) {
                    staged.insert(address.absolute_addr());
                }
            }
        }
        for object in staged {
            *staged_pairs.entry(object).or_default() += 1;
        }
    }

    for index in first..end {
        let evaluation = &kernel.evaluations[index].unit;
        let application = &kernel.applications[index].unit;
        // Staged targets published by this application whose only later
        // access in sequential order is that publication.
        let candidates = application
            .blocks
            .values()
            .flat_map(|block| &block.instructions)
            .filter_map(|instruction| match instruction {
                SIRInstruction::Commit(source, destination, SIROffset::Static(0), _, triggers)
                    if matches!(source.region, WORKING_REGION | SPARSE_WORKING_REGION)
                        && destination.region == STABLE_REGION
                        && source.absolute_addr() == destination.absolute_addr()
                        && triggers.is_empty() =>
                {
                    Some(source.absolute_addr())
                }
                _ => None,
            })
            .filter(|object| {
                last_evaluation.get(object) == Some(&index)
                    && application_count.get(object) == Some(&1)
                    && !called_staged.contains(object)
                    && staged_pairs.get(object) == Some(&1)
            })
            .collect::<crate::HashSet<_>>();
        if candidates.is_empty() {
            continue;
        }
        // The sequential elimination decides which candidates the part
        // itself allows to publish directly.
        let (mut merged, boundaries) = celox_sir::merge_sir_eu_refs(&[evaluation, application]);
        eliminate_working_round_trip(&mut merged, &boundaries);
        let still_published = merged
            .blocks
            .values()
            .flat_map(|block| &block.instructions)
            .filter_map(|instruction| match instruction {
                SIRInstruction::Commit(source, destination, ..)
                    if destination.region == STABLE_REGION =>
                {
                    Some(source.absolute_addr())
                }
                _ => None,
            })
            .collect::<crate::HashSet<_>>();
        let direct = candidates
            .into_iter()
            .filter(|object| !still_published.contains(object))
            .collect::<crate::HashSet<_>>();
        if direct.is_empty() {
            continue;
        }
        rewrite_direct_publication(&mut kernel.evaluations[index].unit, &direct);
        rewrite_direct_publication(&mut kernel.applications[index].unit, &direct);
    }
}

/// Redirect staged accesses of `direct` targets to STABLE and drop their
/// seed and publication commits.
fn rewrite_direct_publication(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    direct: &crate::HashSet<AbsoluteAddr>,
) {
    let staged = |address: &RegionedAbsoluteAddr| {
        matches!(address.region, WORKING_REGION | SPARSE_WORKING_REGION)
            && direct.contains(&address.absolute_addr())
    };
    for block in unit.blocks.values_mut() {
        block
            .instructions
            .retain_mut(|instruction| match instruction {
                SIRInstruction::Commit(source, destination, ..) => {
                    !(direct.contains(&source.absolute_addr())
                        && source.absolute_addr() == destination.absolute_addr()
                        && (staged(source) || staged(destination)))
                }
                SIRInstruction::Load(_, address, ..) | SIRInstruction::Store(address, ..) => {
                    if staged(address) {
                        address.region = STABLE_REGION;
                    }
                    true
                }
                _ => true,
            });
    }
}

/// Apply the per-unit stages of the late combinational pipeline, in the same
/// order as the sequential kernel, to every partitioned comb unit.
pub(super) fn optimize_late_parallel_comb(
    program: &mut OptimizationContext<'_>,
    opt: &crate::OptimizeOptions,
    options: &PassOptions,
) {
    if program
        .sir
        .parallel
        .as_ref()
        .is_none_or(|parallel| parallel.observe.is_empty())
    {
        return;
    }
    let on = |pass: SirPass| opt.is_enabled(pass);
    let packed_scatter_store =
        on(SirPass::PackedScatterStore).then(|| PackedScatterStorePass::for_program(program));
    let indexed_store_recovery =
        on(SirPass::IndexedStoreRecovery).then(|| IndexedStoreRecoveryPass::for_program(program));
    let sparse_case_dispatch = on(SirPass::SparseCaseDispatch)
        .then(|| SparseCaseDispatchPass::new(program.layout_requirements.state_aliases()));
    let parallel = program
        .sir
        .parallel
        .as_mut()
        .expect("checked parallel program above");
    for LaneUnit { unit, .. } in &mut parallel.observe {
        let watermark = unit.blocks.keys().map(|block| block.0).max().unwrap_or(0);
        if on(SirPass::LoopIdiom) {
            pass_manager::run_pass(&LoopIdiomPass, unit, options);
        }
        if let Some(pass) = &packed_scatter_store {
            pass_manager::run_pass(pass, unit, options);
        }
        if let Some(pass) = &indexed_store_recovery {
            pass_manager::run_pass(pass, unit, options);
        }
        if on(SirPass::GuardedRegionSinking) {
            pass_manager::run_pass(&GuardedRegionSinkingPass, unit, options);
        }
        if let Some(pass) = &sparse_case_dispatch {
            pass_manager::run_pass(pass, unit, options);
        }
        if on(SirPass::BranchifyMux) {
            // These stages follow the opt-in of the passes they belong to.
            if pass_manager::ExecutionUnitPass::handles_calls(&BranchifyMuxPass)
                || !pass_manager::makes_calls(unit)
            {
                pass_branchify_mux::run_late_branchify_mux(unit, options, watermark);
            }
            if pass_manager::ExecutionUnitPass::handles_calls(&GuardedRegionSinkingPass)
                || !pass_manager::makes_calls(unit)
            {
                pass_guarded_region_sinking::sink_pure_values_with_predicate_repair(unit);
            }
            pass_manager::run_pass(&PhiOutcomeCompressionPass, unit, options);
        }
        if on(SirPass::Gvn) {
            pass_manager::run_pass(&GvnPass, unit, options);
        }
        if on(SirPass::ControlFlowSimplify) {
            pass_manager::run_pass(&ControlFlowSimplifyPass, unit, options);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use celox_sir::{LaneUnit, ParallelEventKernel};

    fn address(region: u32, var: u32) -> RegionedAbsoluteAddr {
        RegionedAbsoluteAddr {
            region,
            instance_id: InstanceId(0),
            var_id: StateObjectId::from_raw(var),
        }
    }

    fn unit(
        instructions: Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    ) -> LaneUnit<RegionedAbsoluteAddr> {
        let mut register_map = crate::HashMap::default();
        register_map.insert(RegisterId(0), RegisterType::Logic { width: 8 });
        LaneUnit::new(
            0,
            ExecutionUnit {
                entry_block_id: BlockId(0),
                blocks: [(
                    BlockId(0),
                    BasicBlock {
                        id: BlockId(0),
                        params: Vec::new(),
                        instructions,
                        terminator: SIRTerminator::Return,
                    },
                )]
                .into_iter()
                .collect(),
                register_map,
            },
        )
    }

    fn commit(from: u32, to: u32, var: u32) -> SIRInstruction<RegionedAbsoluteAddr> {
        SIRInstruction::Commit(
            address(from, var),
            address(to, var),
            SIROffset::Static(0),
            8,
            Vec::new(),
        )
    }

    fn store(region: u32, var: u32) -> SIRInstruction<RegionedAbsoluteAddr> {
        SIRInstruction::Store(
            address(region, var),
            SIROffset::Static(0),
            8,
            RegisterId(0),
            Vec::new(),
            Vec::new(),
        )
    }

    fn load(region: u32, var: u32) -> SIRInstruction<RegionedAbsoluteAddr> {
        SIRInstruction::Load(RegisterId(0), address(region, var), SIROffset::Static(0), 8)
    }

    /// Two parts staging objects 0 and 1. The second evaluation reads
    /// object 0 when `later_reader` is set.
    fn kernel(later_reader: bool) -> ParallelEventKernel<RegionedAbsoluteAddr> {
        let mut second = vec![commit(STABLE_REGION, WORKING_REGION, 1)];
        if later_reader {
            second.push(load(STABLE_REGION, 0));
        }
        second.push(store(WORKING_REGION, 1));
        ParallelEventKernel {
            evaluations: vec![
                unit(vec![
                    commit(STABLE_REGION, WORKING_REGION, 0),
                    store(WORKING_REGION, 0),
                ]),
                unit(second),
            ],
            applications: vec![
                unit(vec![commit(WORKING_REGION, STABLE_REGION, 0)]),
                unit(vec![commit(WORKING_REGION, STABLE_REGION, 1)]),
            ],
        }
    }

    fn instructions(
        unit: &LaneUnit<RegionedAbsoluteAddr>,
    ) -> &[SIRInstruction<RegionedAbsoluteAddr>] {
        &unit.unit.blocks[&BlockId(0)].instructions
    }

    #[test]
    fn evaluations_publish_targets_no_later_unit_accesses() {
        let mut kernel = kernel(false);
        publish_kernel_directly(&mut kernel);
        for part in 0..2 {
            assert_eq!(
                instructions(&kernel.evaluations[part]),
                [store(STABLE_REGION, part as u32)]
            );
            assert!(instructions(&kernel.applications[part]).is_empty());
        }
    }

    #[test]
    fn a_target_read_by_a_later_evaluation_stays_staged() {
        let mut kernel = kernel(true);
        publish_kernel_directly(&mut kernel);
        assert_eq!(
            instructions(&kernel.evaluations[0]),
            [
                commit(STABLE_REGION, WORKING_REGION, 0),
                store(WORKING_REGION, 0)
            ]
        );
        assert_eq!(
            instructions(&kernel.applications[0]),
            [commit(WORKING_REGION, STABLE_REGION, 0)]
        );
        // The reader's own target is still published directly.
        assert_eq!(
            instructions(&kernel.evaluations[1]),
            [load(STABLE_REGION, 0), store(STABLE_REGION, 1)]
        );
        assert!(instructions(&kernel.applications[1]).is_empty());
    }

    #[test]
    fn only_pairs_crossing_a_fallible_call_stay_staged() {
        let call = SIRInstruction::Call {
            function: celox_sir::FunctionId(0),
            frame: RegisterId(0),
            args: Vec::new(),
            outputs: Vec::new(),
            dst: None,
            effects: std::sync::Arc::new(celox_sir::CallEffects {
                may_fail: true,
                ..Default::default()
            }),
        };
        let mut k = kernel(false);
        k.evaluations[1]
            .unit
            .blocks
            .get_mut(&BlockId(0))
            .unwrap()
            .instructions
            .insert(0, call.clone());
        publish_kernel_directly(&mut k);
        assert_eq!(instructions(&k.applications[0]).len(), 1);
        assert!(instructions(&k.applications[1]).is_empty());

        let mut k = kernel(false);
        k.applications[0]
            .unit
            .blocks
            .get_mut(&BlockId(0))
            .unwrap()
            .instructions
            .push(call);
        publish_kernel_directly(&mut k);
        assert!(matches!(
            instructions(&k.applications[0]),
            [SIRInstruction::Call { .. }]
        ));
        assert_eq!(instructions(&k.applications[1]).len(), 1);
    }

    /// A call touching a target's staged storage keeps accessing it in its
    /// function, so that target stays staged; the other part's target is
    /// still published directly.
    #[test]
    fn a_target_whose_staged_storage_a_call_touches_stays_staged() {
        let mut kernel = kernel(false);
        let call = SIRInstruction::Call {
            function: celox_sir::FunctionId(0),
            frame: RegisterId(0),
            args: Vec::new(),
            outputs: Vec::new(),
            dst: None,
            effects: std::sync::Arc::new(celox_sir::CallEffects {
                reads: vec![address(WORKING_REGION, 0)],
                ..Default::default()
            }),
        };
        kernel.evaluations[0]
            .unit
            .blocks
            .get_mut(&BlockId(0))
            .unwrap()
            .instructions
            .push(call.clone());
        publish_kernel_directly(&mut kernel);
        assert_eq!(
            instructions(&kernel.evaluations[0]),
            [
                commit(STABLE_REGION, WORKING_REGION, 0),
                store(WORKING_REGION, 0),
                call
            ]
        );
        assert_eq!(
            instructions(&kernel.applications[0]),
            [commit(WORKING_REGION, STABLE_REGION, 0)]
        );
        assert_eq!(
            instructions(&kernel.evaluations[1]),
            [store(STABLE_REGION, 1)]
        );
    }
}
