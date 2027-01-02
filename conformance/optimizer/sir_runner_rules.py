"""Extract the main unit schedules before lane and late optimization."""

import re

from typed_rules import PathReader, blocks, match, unique

RUN = "optimize_with_options"
SELECT = RUN + "::{closure#6}::{closure#0}"
KEYS = (
    "transitionBuilder", "inputBuilder", "lateBuilder", "postBuilder", "observeBuilder",
    "sampleBuilder", "publishBuilder", "processBuilder", "functionBuilder", "first", "second",
    "readEntry", "writeEntry", "sinking", "forwarding", "compare", "op", "lateEntry",
)


def from_source(_function, one, runner):
    source = one(r"(?ms)^pub\(super\)\s+fn\s+optimize_with_options\(.*?^\}", runner.read_text())
    source = re.sub(r"//[^\n]*", "", source)
    source = re.sub(r"tracing::debug!\(.*?\);", "", source, flags=re.S)
    expected = """
pub(super) fn optimize_with_options(
    program: &mut OptimizationContext,
    max_inflight_loads: usize,
    four_state: bool,
    opt: &crate::OptimizeOptions,
    preserve_element_storage_layout: bool,
) {
    let timing = opt.diagnostics.pass_timing;
    let options = PassOptions {
        max_inflight_loads,
        four_state,
        optimize_options: opt.clone(),
        preserve_element_storage_layout,
        known_two_state_objects: None,
    };
    let unpacked_element_widths = Arc::new(
        program
            .design
            .state_objects
            .iter()
            .filter_map(|(&address, metadata)| {
                let element_count = metadata
                    .array_dims
                    .iter()
                    .try_fold(1usize, |count, &dimension| count.checked_mul(dimension))?;
                (!metadata.array_dims.is_empty()
                    && element_count != 0
                    && metadata.width % element_count == 0)
                    .then_some((address, metadata.width / element_count))
            })
            .collect::<crate::HashMap<_, _>>(),
    );
    let element_widths = Arc::new(
        unpacked_element_widths
            .iter()
            .flat_map(|(&address, &element_width)| {
                [STABLE_REGION, WORKING_REGION, SPARSE_WORKING_REGION].map(move |region| {
                    (
                        RegionedAbsoluteAddr::from_absolute_addr(region, address),
                        element_width,
                    )
                })
            })
            .collect::<crate::HashMap<_, _>>(),
    );
    let on = |pass: SirPass| opt.is_enabled(pass);
    canonicalize_required(program);
    let phase_start = timing.then(crate::timing::now);
    if timing {
        for (trigger, units) in program
            .sir
            .updates
            .groups(celox_sir::UpdateEntry::Transition)
        {
            for (index, eu) in units.iter().enumerate() {
                let instruction_count: usize = eu
                    .blocks
                    .values()
                    .map(|block| block.instructions.len())
                    .sum();
            }
        }
    }
    let pipeline_builder = builder::PipelineBuilder::new(
        opt,
        Arc::clone(&unpacked_element_widths),
        Arc::clone(&element_widths),
    );
    let ff_passes = pipeline_builder.transitionBuilder(program);
    let comb_ff_passes = pipeline_builder.inputBuilder(program);
    let comb_ff_late_passes = pipeline_builder.lateBuilder(program);
    let ff_post_passes = pipeline_builder.postBuilder();
    let comb_passes = pipeline_builder.observeBuilder(program);
    let ff_eu_count: usize = program
        .sir
        .updates
        .groups(celox_sir::UpdateEntry::Transition)
        .map(|(_, units)| units.len())
        .sum();
    let comb_ff_eu_count: usize = program
        .sir
        .updates
        .groups(celox_sir::UpdateEntry::FromInputs)
        .map(|(_, units)| units.len())
        .sum();
    let eu_count = ff_eu_count + comb_ff_eu_count;
    let comb_phase_start = timing.then(crate::timing::now);
    let comb_eu_count = program.sir.updates.observe.len();
    let sir = &mut *program.sir;
    let mut observations = sir.updates.observe.as_mut_slice();
    for (at, first_passes) in [
        (celox_sir::UpdateEntry::FIRST, &ff_passes),
        (celox_sir::UpdateEntry::SECOND, &comb_ff_passes),
    ] {
        optimize_unit_groups_cached(at.groups_mut(&mut sir.updates.events), &options, |units| {
            let observe = std::mem::take(&mut observations);
            let count = observe.len();
            pass_manager::for_each_unit(observe.iter_mut().chain(units), &options, |index, eu| {
                if index CMP count {
                    if timing {
                        let inst_count: usize =
                            eu.blocks.values().map(|b| b.instructions.len()).sum();
                    }
                    comb_passes.run(eu, &options);
                } else {
                    first_passes.run(eu, &options);
                }
            });
        });
        if at OP celox_sir::UpdateEntry::LATEENTRY {
            optimize_unit_groups_cached(
                at.groups_mut(&mut sir.updates.events),
                &options,
                |units| comb_ff_late_passes.run_parallel(units, &options),
            );
        }
        optimize_unified_commit_groups(
            at.groups_mut(&mut sir.updates.events),
            on(SirPass::SINKING),
            on(SirPass::FORWARDING),
        );
        optimize_unit_groups_cached(at.groups_mut(&mut sir.updates.events), &options, |units| {
            ff_post_passes.run_parallel(units, &options)
        });
    }
    if let Some(s) = phase_start {
    }
    if let Some(s) = comb_phase_start {
    }
    let phase_start = timing.then(crate::timing::now);
    let eval_only_passes = pipeline_builder.sampleBuilder(program);
    let eu_count: usize = program
        .sir
        .updates
        .groups(celox_sir::UpdateEntry::Sample)
        .map(|(_, units)| units.len())
        .sum();
    optimize_unit_groups_cached(
        program
            .sir
            .updates
            .groups_mut(celox_sir::UpdateEntry::READENTRY),
        &options,
        |units| eval_only_passes.run_parallel(units, &options),
    );
    if let Some(s) = phase_start {
    }
    let phase_start = timing.then(crate::timing::now);
    let apply_passes = pipeline_builder.publishBuilder();
    let eu_count: usize = program
        .sir
        .updates
        .groups(celox_sir::UpdateEntry::Publish)
        .map(|(_, units)| units.len())
        .sum();
    for units in program
        .sir
        .updates
        .groups_mut(celox_sir::UpdateEntry::WRITEENTRY)
        .map(|(_, units)| units)
    {
        for eu in units {
            apply_passes.run(eu, &options);
        }
    }
    if let Some(s) = phase_start {
    }
    let phase_start = timing.then(crate::timing::now);
    let process_passes = pipeline_builder.processBuilder();
    process_passes.run_parallel(&mut program.sir.processes, &options);
    if let Some(s) = phase_start {
        let count = program.sir.processes.len();
    }
    if !program.sir.functions.is_empty() {
        let phase_start = timing.then(crate::timing::now);
        let function_passes = pipeline_builder.functionBuilder();
        function_passes.run_functions_parallel(
            &mut program.sir.functions,
            |function| &mut function.unit,
            &options,
        );
        if let Some(s) = phase_start {
            let count = program.sir.functions.len();
        }
    }
    super::parallel::optimize_parallel_units(
        program,
        &comb_passes,
        &eval_only_passes,
        &apply_passes,
        &options,
    );
    super::parallel::publish_parallel_ff_directly(program);
    super::late::optimize_late_comb(program, opt, &options, &unpacked_element_widths);
    super::parallel::optimize_late_parallel_comb(program, opt, &options);
    if opt.diagnostics.mux_chain_stats {
        super::diagnostics::dump_mux_chain_stats(&program.sir.updates.observe);
    }
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for key in KEYS:
        name = {"compare": "CMP"}.get(key, key if key.endswith("Builder") else key.upper())
        field = {"compare": "[<>]=?", "op": "[!=]="}.get(key, "[A-Za-z_]+")
        pattern = pattern.replace(name, f"(?P<{key}>{field})")
    result = re.fullmatch(pattern, re.sub(r"\s+", "", source))
    if result is None:
        raise ValueError("unexpected SIR pipeline body")
    return tuple(result[key] for key in KEYS)


def reader(text, name):
    def normalize(line):
        for old, new in (
            ("celox_design::", ""),
            ("celox_sir::", ""),
            ("std::collections::", ""),
            ("std::vec::", ""),
            ("std::hash::", ""),
            ("fxhash::", ""),
            ("RegionedAbsoluteAddrBase<StateObjectId>", "Addr"),
            ("AbsoluteAddrBase<StateObjectId>", "Abs"),
            ("BuildHasherDefault<FxHasher>", "H"),
            ("ExecutionUnit<Addr>", "EU"),
            ("BasicBlock<Addr>", "Block"),
            ("SIRInstruction<Addr>", "Inst"),
            ("{closure@UpdateEntry::groups_mut<Abs, Addr>::{closure#0}}", "Filter"),
            ("pipeline::builder::PipelineBuilder", "Builder"),
            ("PassManager<Addr>", "Manager"),
            ("StateUpdates<Abs, Addr>", "Updates"),
            ("SirProgram<Abs, Addr>", "Sir"),
            ("std::option::", ""),
            ("FilterMap<hash_map::IterMut<'_, Abs, EventEntries<Vec<EU>>>, Filter>", "Groups"),
            ("std::slice::IterMut<'_, EU>", "Iter"),
            ("std::sync::", ""),
            ("pipeline::runner::", ""),
            ("optimizer::pipeline::pass_manager::ExecutionUnitPassManager", "Manager"),
            ("pipeline::pass_manager::ExecutionUnitPassManager", "Manager"),
            ("policy::", ""),
            ("EventEntries<Vec<EU>>", "Entries"),
            ("PipelineBuilder::<'_>", "Builder"),
            ("optimizer::optimize_with_options::promoted", "Promoted"),
        ):
            line = line.replace(old, new)
        return re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/pipeline/runner\.rs:\d+:\d+: \d+:\d+\}",
                      "Closure", line)

    return PathReader({k: normalize(v) for k, v in blocks(text, name).items()})


def complete(p):
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted SIR runner blocks")
    return p.bound


def diagnostics(p, marker):
    """Find the unique rejoin through counters, timing, and tracing.

    Explore both outcomes. Rust source separately fixes the surrounding
    statements. Never skip a program change or a pass-manager invocation.
    """
    todo = [p.label]
    reached = set()
    joins = set()
    while todo:
        label = todo.pop()
        if label in reached:
            continue
        reached.add(label)
        row = p.graph[label]
        if marker in row:
            joins.add(label)
            continue
        if row == "unreachable;":
            p.seen.add(label)
            continue
        if label in p.seen or re.search(
            r"Manager::|Builder::|groups_mut|= optimize_|canonicalize_|publish_parallel|"
            r"&mut \(|\(\*_\d+\).*? = (?:move|copy) _\d+;|\b(?:copy|move) _1\b", row
        ):
            raise ValueError(f"unexpected work during SIR profiling: {row}")
        p.seen.add(label)
        successors = re.findall(r"(?<!unwind: )\bbb\d+\b", row)
        if not successors and not row.endswith("unwind continue;"):
            raise ValueError(f"unexpected exit in SIR profiling: {row}")
        todo.extend(successors)
    p.label = unique(joins, "continuation after SIR profiling")


def schedule(text):
    p = reader(text, RUN)

    # Pass options and widths
    p.normal("$dropWidths = const false; $timing = copy (((*_4).11: SirDiagnostics).0: bool); $cloned = "
             "<OptimizeOptions as Clone>::clone(copy _4)")
    p.call("$_a = Option::<Arc<HashSet<Abs, H>>>::None; $options = PassOptions { max_inflight_loads: copy _2, "
           "four_state: copy _3, optimize_options: move $cloned, preserve_element_storage_layout: copy _5, "
           "known_two_state_objects: move $_a }; $_b = no_retag copy ((*_1).1: &ElaboratedDesign<Abs>); $_c = "
           "&((*$_b).2: HashMap<Abs, VariableMetadata, H>); $metadata = HashMap::<Abs, VariableMetadata, "
           "H>::iter(move $_c)")
    p.call("$byWidth = <hash_map::Iter<'_, Abs, VariableMetadata> as Iterator>::filter_map::<(Abs, usize), "
           "Closure>(move $metadata, const ZeroSized: Closure)")
    p.call("$collected = <FilterMap<hash_map::Iter<'_, Abs, VariableMetadata>, Closure> as "
           "Iterator>::collect::<HashMap<Abs, usize, H>>(move $byWidth)")
    p.call("$widths = Arc::<HashMap<Abs, usize, H>>::new(move $collected)")
    p.call("$_a = &$widths; $unpacked = <Arc<HashMap<Abs, usize, H>> as Deref>::deref(move $_a)")
    p.call("$dims = HashMap::<Abs, usize, H>::iter(copy $unpacked)")
    p.call("$pairs = <hash_map::Iter<'_, Abs, usize> as Iterator>::flat_map::<[(Addr, usize); 3], Closure>(move "
           "$dims, const ZeroSized: Closure)")
    p.call("$elements = <FlatMap<hash_map::Iter<'_, Abs, usize>, [(Addr, usize); 3], Closure> as "
           "Iterator>::collect::<HashMap<Addr, usize, H>>(move $pairs)")
    p.call("$layout = Arc::<HashMap<Addr, usize, H>>::new(move $elements)")
    p.call("$enabled = Closure { opt: copy _4 }; $_a = canonicalize_required(copy _1)")

    diagnostics(p, " as Clone>::clone(")

    # Construct the fused and combinational pipelines
    p.call("$_a = &$widths; $left = <Arc<HashMap<Abs, usize, H>> as Clone>::clone(copy $_a)")
    p.call("$dropWidths = const true; $_a = &$layout; $right = <Arc<HashMap<Addr, usize, H>> as "
           "Clone>::clone(copy $_a)")
    p.call("$dropWidths = const false; $builder = Builder::new(copy _4, move $left, move $right)")
    p.call("$dropWidths = const false; $_a = &$builder; $_b = &(*_1); $ff = Builder::%transitionBuilder(move "
           "$_a, move $_b)")
    p.call("$_a = &$builder; $_b = &(*_1); $combFF = Builder::%inputBuilder(move $_a, move $_b)")
    p.call("$_a = &$builder; $_b = &(*_1); $late = Builder::%lateBuilder(move $_a, move $_b)")
    p.call("$_a = &$builder; $post = Builder::%postBuilder(move $_a)")
    p.call("$_a = &$builder; $_b = &(*_1); $comb = Builder::%observeBuilder(move $_a, move $_b)")

    diagnostics(p, "::as_mut_slice(")

    # Take observations once, then visit both fused entries
    p.call("$sir = no_retag copy ((*_1).0: &mut Sir); $_a = &mut (((*$sir).0: Updates).0: Vec<EU>); "
           "$observations = Vec::<EU>::as_mut_slice(move $_a)")
    p.call("$_a = %first; $_b = &$ff; $_c = (move $_a, move $_b); $_d = %second; $_e = &$combFF; $_f = (move "
           "$_d, copy $_e); $_g = [move $_c, move $_f]; $initial = <[(UpdateEntry, &Manager); 2] as "
           "IntoIterator>::into_iter(move $_g)")
    p.block("$iter = move $initial; goto -> @nextGroupKind;")
    p.at("nextGroupKind").call("$_a = &mut $iter; $pair = <std::array::IntoIter<(UpdateEntry, &Manager), 2> as "
                               "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($pair); switchInt(move $_a) -> [0: @exhausted, 1: @hasEvent, otherwise: @dead];")
    p.at("dead").block("unreachable;")
    p.at("hasEvent").call("$event = copy ((($pair as Some).0: (UpdateEntry, &Manager)).0: UpdateEntry); "
                          "$initialPasses = copy ((($pair as Some).0: (UpdateEntry, &Manager)).1: &Manager); "
                          "$_a = &mut (((*$sir).0: Updates).2: HashMap<Abs, Entries, H>); $groups = "
                          "UpdateEntry::groups_mut::<Abs, Addr>(copy $event, copy $_a)")
    p.call("$_a = &$options; $_b = &mut $observations; $_c = &$options; $_d = &$timing; $_e = &$comb; $_f = "
           "Closure { observations: move $_b, options: move $_c, timing: move $_d, comb_passes: move $_e, "
           "first_passes: copy $initialPasses }; $_g = optimize_unit_groups_cached::<'_, Groups, Closure>(move "
           "$groups, copy $_a, move $_f)")
    p.call("$_a = &$event; $_b = const Promoted[%lateId]; $usesLate = <UpdateEntry as PartialEq>::%op(move $_a, "
           "move $_b)")
    p.block("switchInt(move $usesLate) -> [0: @commitsPhase, otherwise: @_next];")
    p.call("$_a = &mut (((*$sir).0: Updates).2: HashMap<Abs, Entries, H>); $later = "
           "UpdateEntry::groups_mut::<Abs, Addr>(copy $event, copy $_a)")
    p.call("$_a = &$options; $_b = &$late; $_c = &$options; $_d = Closure { comb_ff_late_passes: move $_b, "
           "options: move $_c }; $_e = optimize_unit_groups_cached::<'_, Groups, Closure>(move $later, copy "
           "$_a, move $_d)")
    p.block("goto -> @commitsPhase;")
    p.at("exhausted").call("drop($iter)")

    diagnostics(p, "Builder::")

    # Split, process and function paths
    p.call("$_a = &$builder; $_b = &(*_1); $evalOnly = Builder::%sampleBuilder(move $_a, move $_b)")
    diagnostics(p, "StateUpdates::<Abs, Addr>::groups_mut(")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut ((*$_a).0: Updates); $_c = %readEntry; $sample "
           "= StateUpdates::<Abs, Addr>::groups_mut(move $_b, move $_c)")
    p.call("$_a = &$options; $_b = &$evalOnly; $_c = &$options; $_d = Closure { eval_only_passes: move $_b, "
           "options: move $_c }; $_e = optimize_unit_groups_cached::<'_, Groups, Closure>(move $sample, copy "
           "$_a, move $_d)")
    diagnostics(p, "Builder::")
    p.call("$_a = &$builder; $applyOnly = Builder::%publishBuilder(move $_a)")
    diagnostics(p, "StateUpdates::<Abs, Addr>::groups_mut(")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut ((*$_a).0: Updates); $_c = %writeEntry; "
           "$publish = StateUpdates::<Abs, Addr>::groups_mut(move $_b, move $_c)")
    p.call("$unitGroups = <Groups as Iterator>::map::<&mut Vec<EU>, Closure>(move $publish, const ZeroSized: "
           "Closure)")
    p.call("$groupIter = <Map<Groups, Closure> as IntoIterator>::into_iter(move $unitGroups)")
    p.block("$groupLoop = move $groupIter; goto -> @nextPublish;")

    # Whole-event work precedes the post passes
    p.at("commitsPhase").call("$_a = &mut (((*$sir).0: Updates).2: HashMap<Abs, Entries, H>); $commits = "
                              "UpdateEntry::groups_mut::<Abs, Addr>(copy $event, copy $_a)")
    p.call("$_a = &$enabled; $_b = SirPass::%sinking; $_c = (move $_b,); $sink = <Closure as "
           "Fn<(SirPass,)>>::call(move $_a, move $_c)")
    p.call("$_a = &$enabled; $_b = SirPass::%forwarding; $_c = (move $_b,); $forward = <Closure as "
           "Fn<(SirPass,)>>::call(move $_a, move $_c)")
    p.call("$_a = optimize_unified_commit_groups::<'_, Groups>(move $commits, move $sink, move $forward)")
    p.call("$_a = &mut (((*$sir).0: Updates).2: HashMap<Abs, Entries, H>); $finalGroups = "
           "UpdateEntry::groups_mut::<Abs, Addr>(copy $event, copy $_a)")
    p.call("$_a = &$options; $_b = &$post; $_c = &$options; $_d = Closure { ff_post_passes: move $_b, options: "
           "move $_c }; $_e = optimize_unit_groups_cached::<'_, Groups, Closure>(move $finalGroups, copy $_a, "
           "move $_d)")
    p.block("goto -> @nextGroupKind;")
    p.at("nextPublish").call("$_a = &mut $groupLoop; $nextGroup = <Map<Groups, Closure> as Iterator>::next(copy "
                             "$_a)")
    p.block("$_a = discriminant($nextGroup); switchInt(move $_a) -> [0: @processPhase, 1: @publishGroup, "
            "otherwise: @dead];")
    p.at("publishGroup").call("$_a = move (($nextGroup as Some).0: &mut Vec<EU>); $units = <&mut Vec<EU> as "
                              "IntoIterator>::into_iter(copy $_a)")
    p.block("$unitLoop = move $units; goto -> @nextUnitInGroup;")
    p.at("nextUnitInGroup").call("$_a = &mut $unitLoop; $nextUnit = <Iter as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($nextUnit); switchInt(move $_a) -> [0: @nextPublish, 1: @applyUnit, otherwise: "
            "@dead];")
    p.at("applyUnit").call("$_a = move (($nextUnit as Some).0: &mut EU); $_b = &$applyOnly; $_c = &$options; "
                           "$_d = Manager::run(move $_b, copy $_a, copy $_c)")
    p.block("goto -> @nextUnitInGroup;")
    diagnostics(p.at("processPhase"), "Builder::")
    p.call("$_a = &$builder; $process = Builder::%processBuilder(move $_a)")
    p.call("$procPass = &$process; $_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut ((*$_a).2: Vec<EU>); "
           "$procSlice = <Vec<EU> as DerefMut>::deref_mut(copy $_b)")
    p.call("$_a = &$options; $_b = Manager::run_parallel(move $procPass, copy $procSlice, copy $_a)")
    diagnostics(p, "Vec::<FunctionUnit<Addr>>::is_empty(")
    p.call("$_a = no_retag copy ((*_1).0: &mut Sir); $_b = &((*$_a).3: Vec<FunctionUnit<Addr>>); $empty = "
           "Vec::<FunctionUnit<Addr>>::is_empty(move $_b)")
    p.block("switchInt(move $empty) -> [0: @_next, otherwise: @parallelPhase];")
    p.call("$_a = core::bool::<impl bool>::then::<imp::Instant, fn() -> imp::Instant {now}>(copy $timing, now)")
    p.call("$_a = &$builder; $function = Builder::%functionBuilder(move $_a)")
    p.call("$fnPass = &$function; $_a = no_retag copy ((*_1).0: &mut Sir); $_b = &mut ((*$_a).3: "
           "Vec<FunctionUnit<Addr>>); $fnSlice = <Vec<FunctionUnit<Addr>> as DerefMut>::deref_mut(copy $_b)")
    p.block("$_a = &$options; $_b = Manager::run_functions_parallel::<FunctionUnit<Addr>, Closure>(move "
            "$fnPass, copy $fnSlice, const ZeroSized: Closure, copy $_a) -> [return: @_next, unwind: "
            "@_cleanup];")

    diagnostics(p, "optimize_parallel_units(")
    if p.label != p.bound["parallelPhase"]:
        raise ValueError("function and empty paths must join")

    # Hand off to the lane and late pipelines
    p.at("parallelPhase").call("$_a = &$comb; $_b = &$evalOnly; $_c = &$applyOnly; $_d = &$options; $_e = "
                               "optimize_parallel_units(copy _1, copy $_a, copy $_b, copy $_c, copy $_d)")
    p.call("$_a = publish_parallel_ff_directly(copy _1)")
    p.call("$phaseOptions = &$options; $_a = &$widths; $widthMap = <Arc<HashMap<Abs, usize, H>> as "
           "Deref>::deref(copy $_a)")
    p.call("$_a = optimize_late_comb(copy _1, copy _4, copy $phaseOptions, copy $widthMap)")
    p.call("$_a = &$options; $_b = optimize_late_parallel_comb(copy _1, copy _4, copy $_a)")
    diagnostics(p, "return;")
    p.block("return;")
    return complete(p)


def dispatch(text):
    p = reader(text, RUN + "::{closure#2}")
    p.normal("$_a = no_retag copy ((*_1).0: &OptimizeOptions); _0 = OptimizeOptions::is_enabled(copy $_a, copy "
             "_2)")
    p.block("return;")
    complete(p)
    p = reader(text, RUN + "::{closure#6}")
    p.normal("$_a = no_retag copy (_1.0: &mut &mut [EU]); $observe = std::mem::take::<&mut [EU]>(copy $_a)")
    p.normal("$_a = &(*$observe); $count = PtrMetadata(move $_a); $units = core::slice::<impl "
             "[EU]>::iter_mut(copy $observe)")
    p.normal("$work = <Iter as Iterator>::chain::<&mut [EU]>(move $units, copy _2)")
    p.normal("$_a = no_retag copy (_1.1: &PassOptions); $_b = &$count; $_c = no_retag copy (_1.2: &bool); $_d = "
             "no_retag copy (_1.3: &Manager); $_e = no_retag copy (_1.1: &PassOptions); $_f = no_retag copy "
             "(_1.4: &Manager); $_g = Closure { count: move $_b, timing: copy $_c, comb_passes: copy $_d, "
             "options: copy $_e, first_passes: copy $_f }; $_h = for_each_unit::<'_, std::iter::Chain<Iter, "
             "Iter>, Closure>(move $work, copy $_a, move $_g)")
    p.block("_0 = const (); return;")
    complete(p)
    for index in (7, 8, 10):
        p = reader(text, RUN + "::{closure#" + str(index) + "}")
        p.normal("$_a = no_retag copy (_1.0: &Manager); $_b = no_retag copy (_1.1: &PassOptions); _0 = "
                 "Manager::run_parallel(copy $_a, copy _2, copy $_b)")
        p.block("return;")
        complete(p)
    p = reader(text, RUN + "::{closure#12}")
    p.block("_0 = move (_2.1: &mut Vec<EU>); return;")
    complete(p)
    p = reader(text, RUN + "::{closure#13}")
    p.block("_0 = &mut ((*_2).0: EU); return;")
    complete(p)
    p = reader(text, SELECT)
    p.block("$_a = no_retag copy ((*_1).0: &usize); $_b = copy (*$_a); $_c = %compare(copy _2, move $_b); "
            "switchInt(move $_c) -> [0: @fused, otherwise: @observation];")
    diagnostics(p.at("observation"), "Manager::run(")
    p.normal("$_a = no_retag copy ((*_1).2: &Manager); $_b = no_retag copy ((*_1).3: "
                               "&PassOptions); $_c = Manager::run(copy $_a, copy _3, copy $_b)")
    p.block("_0 = const (); goto -> @done;")
    p.at("fused").normal("$_a = no_retag copy ((*_1).4: &Manager); $_b = no_retag copy ((*_1).3: &PassOptions); "
                         "$_c = Manager::run(copy $_a, copy _3, copy $_b)")
    p.block("_0 = const (); goto -> @done;")
    p.at("done").block("return;")
    return complete(p)["compare"]


def promoted(text):
    index = schedule(text)["lateId"]
    return RUN + f"::promoted[{index}]"


def from_mir(text):
    data = schedule(text)
    late = blocks(text, RUN + "::promoted[" + data["lateId"] + "]", const=True)
    name = match(unique(late.values(), "late SIR entry"), "$v = %entry; _0 = &$v; return;")
    data["lateEntry"] = name["entry"]
    data["op"] = {"eq": "==", "ne": "!="}[data["op"]]
    data["compare"] = {"Lt": "<", "Le": "<=", "Ge": ">=", "Gt": ">"}[dispatch(text)]
    return tuple(data[k] for k in KEYS)


def emit(data):
    managers = {
        "fused_ff": "fusedFF", "fused_comb_ff": "fusedCombFF", "fused_comb_ff_late": "fusedLate",
        "fused_ff_post": "fusedPost", "combinational": "combinational", "eval_only": "evalOnly",
        "apply_only": "applyOnly", "process": "process", "function": "function",
    }
    entries = {"Transition": "transition", "FromInputs": "fromInputs", "Sample": "sample", "Publish": "publish"}
    gates = {"CommitSinking": "sink", "InlineCommitForwarding": "forward"}
    expected = ("fusedFF", "fusedCombFF", "fusedLate", "fusedPost", "combinational",
                "evalOnly", "applyOnly", "process", "function", "transition", "fromInputs",
                "sample", "publish", "sink", "forward", "<", "=", "fromInputs")
    code = """
namespace Optimizer.Projected.Runner
open Sparse (Entry)

inductive Builder where
  | fusedFF | fusedCombFF | fusedLate | fusedPost
  | combinational | evalOnly | applyOnly | process | function
  deriving DecidableEq

inductive Gate where
  | sink | forward
  deriving DecidableEq

"""
    for key, value, spec in zip(KEYS, data, expected, strict=True):
        if key == "compare":
            op = {"<": "<", "<=": "≤", ">": ">", ">=": "≥"}[value]
            code += f"""def compare (index count : Nat) := decide (index {op} count)
theorem runner_compare (i n : Nat) : compare i n = decide (i < n) := by rfl
"""
        elif key == "op":
            op = {"==": "=", "!=": "≠"}[value]
            code += f"""def op (x y : Entry) := decide (x {op} y)
theorem runner_op (x y : Entry) : op x y = decide (x = y) := by rfl
"""
        else:
            if key.endswith("Builder"):
                kind, names = "Builder", managers
            elif key in ("sinking", "forwarding"):
                kind, names = "Gate", gates
            else:
                kind, names = "Entry", entries
            code += f"""def {key} := {kind}.{names[value]}
theorem runner_{key} : {key} = {kind}.{spec} := by rfl
"""
        code += f"#print axioms runner_{key}\n\n"
    return code + "end Optimizer.Projected.Runner\n"
