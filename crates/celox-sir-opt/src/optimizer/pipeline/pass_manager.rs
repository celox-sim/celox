use crate::HashMap;
use crate::PassOptions;
use crate::ir::{AbsoluteAddr, ExecutionUnit, RegionedAbsoluteAddr, SIRInstruction, SIROffset};
use std::sync::Arc;

pub(in crate::optimizer) trait ExecutionUnitPass: Send + Sync {
    fn name(&self) -> &'static str;
    fn run(&self, eu: &mut ExecutionUnit<RegionedAbsoluteAddr>, options: &PassOptions);

    /// Whether the pass handles [`SIRInstruction::Call`]s: it reads every
    /// instruction's state accesses through `state_reads`/`state_writes`
    /// rather than assuming instructions other than Load, Store and Commit
    /// touch no state. A pass that does not is never run on a unit with a
    /// call; a pass opts in once a test with a writing call between two of
    /// its accesses shows it handles them.
    fn handles_calls(&self) -> bool {
        false
    }
}

/// Whether `eu` makes a function call.
pub(in crate::optimizer) fn makes_calls(eu: &ExecutionUnit<RegionedAbsoluteAddr>) -> bool {
    eu.blocks
        .values()
        .flat_map(|block| &block.instructions)
        .any(|instruction| matches!(instruction, SIRInstruction::Call { .. }))
}

/// Run one pass outside a manager, as the program-wide stages do, unless it
/// does not handle the calls `eu` makes.
pub(in crate::optimizer) fn run_pass(
    pass: &dyn ExecutionUnitPass,
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    options: &PassOptions,
) {
    if pass.handles_calls() || !makes_calls(eu) {
        pass.run(eu, options);
    }
}

#[derive(Default)]
pub(in crate::optimizer) struct ExecutionUnitPassManager {
    passes: Vec<Box<dyn ExecutionUnitPass>>,
    unpacked_element_widths: Arc<HashMap<AbsoluteAddr, usize>>,
}

impl ExecutionUnitPassManager {
    pub(in crate::optimizer) fn new() -> Self {
        Self::default()
    }

    pub(in crate::optimizer) fn with_unpacked_element_widths(
        mut self,
        unpacked_element_widths: Arc<HashMap<AbsoluteAddr, usize>>,
    ) -> Self {
        self.unpacked_element_widths = unpacked_element_widths;
        self
    }

    pub(in crate::optimizer) fn add_pass<P>(&mut self, pass: P)
    where
        P: ExecutionUnitPass + 'static,
    {
        self.passes.push(Box::new(pass));
    }

    pub(in crate::optimizer) fn run(
        &self,
        eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        options: &PassOptions,
    ) {
        let calls = makes_calls(eu);
        self.run_passes(eu, options, calls);
    }

    /// Run the pipeline over the body of a function unit. Only passes that
    /// handle calls see it, whether or not it makes one: its frame slots
    /// live only during its activation, and the caller's state accesses
    /// surround it, which a pass that does not handle calls may not assume
    /// away.
    pub(in crate::optimizer) fn run_function(
        &self,
        eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        options: &PassOptions,
    ) {
        self.run_passes(eu, options, true);
    }

    fn run_passes(
        &self,
        eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
        options: &PassOptions,
        calls: bool,
    ) {
        let diagnostics = &options.optimize_options.diagnostics;
        let timing = diagnostics.pass_timing;
        let verify_boundaries = cfg!(debug_assertions) || diagnostics.verify_boundaries;
        let verify_passes = diagnostics.verify_passes;
        if verify_boundaries {
            if let Err(error) = eu.verify_result() {
                panic!("before SIR pass pipeline: {error}");
            }
        }
        if verify_passes
            && let Err(error) =
                verify_unpacked_element_boundaries(eu, &self.unpacked_element_widths)
        {
            panic!("before SIR pass pipeline: {error}");
        }
        for pass in &self.passes {
            if calls && !pass.handles_calls() {
                continue;
            }
            let start = timing.then(crate::timing::now);
            pass.run(eu, options);
            if verify_passes {
                if let Err(error) = eu.verify_result() {
                    panic!("after SIR pass {}: {error}", pass.name());
                }
                if let Err(error) =
                    verify_unpacked_element_boundaries(eu, &self.unpacked_element_widths)
                {
                    panic!("after SIR pass {}: {error}", pass.name());
                }
            }
            if let Some(start) = start {
                let elapsed = start.elapsed();
                if elapsed.as_millis() > 0 {
                    tracing::debug!("[pass-timing] {:>40}: {:?}", pass.name(), elapsed);
                }
            }
        }
        if verify_boundaries {
            if let Err(error) = eu.verify_result() {
                panic!("after SIR pass pipeline: {error}");
            }
        }
    }

    /// Run the same ordered pipeline over independent execution units.
    ///
    /// Workers take the units in place, the largest first, so only unrelated
    /// per-unit work overlaps and each unit ends as a sequential run leaves
    /// it.
    pub(in crate::optimizer) fn run_parallel(
        &self,
        units: &mut [ExecutionUnit<RegionedAbsoluteAddr>],
        options: &PassOptions,
    ) {
        for_each_unit(units.iter_mut(), options, |_, eu| self.run(eu, options));
    }

    /// [`Self::run_function`] over the bodies of function units, as
    /// [`Self::run_parallel`] runs units.
    pub(in crate::optimizer) fn run_functions_parallel<T: Send>(
        &self,
        functions: &mut [T],
        unit: impl Fn(&mut T) -> &mut ExecutionUnit<RegionedAbsoluteAddr> + Sync,
        options: &PassOptions,
    ) {
        for_each_unit(functions.iter_mut().map(unit), options, |_, eu| {
            self.run_function(eu, options)
        });
    }
}

/// Execute independent unit-local work with one compile-thread budget.
/// Keep original indices for per-unit metadata even when larger units
/// begin first. The caller participates in the queue.
pub(super) fn for_each_unit<'a>(
    units: impl Iterator<Item = &'a mut ExecutionUnit<RegionedAbsoluteAddr>>,
    options: &PassOptions,
    run: impl Fn(usize, &mut ExecutionUnit<RegionedAbsoluteAddr>) + Sync,
) {
    let workers = if cfg!(target_arch = "wasm32") {
        1
    } else {
        units.size_hint().0.min(
            std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(options.optimize_options.compile_threads()),
        )
    };
    if workers <= 1 {
        for (index, eu) in units.enumerate() {
            run(index, eu);
        }
        return;
    }
    let mut pending = units
        .enumerate()
        .map(|(index, eu)| {
            let work = eu.blocks.len()
                + eu.blocks
                    .values()
                    .map(|block| block.instructions.len())
                    .sum::<usize>();
            (work, index, eu)
        })
        .collect::<Vec<_>>();
    pending.sort_unstable_by_key(|(work, index, _)| (*work, *index));
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: scoped SIR workers pop independent units from this queue"
    )]
    let pending = std::sync::Mutex::new(pending);
    let work = || loop {
        let task = pending
            .lock()
            .expect("SIR optimization work queue must not be poisoned")
            .pop();
        let Some((_, index, eu)) = task else { break };
        run(index, eu);
    };
    std::thread::scope(|scope| {
        for _ in 1..workers {
            scope.spawn(work);
        }
        work();
    });
}

pub(super) fn verify_unpacked_element_boundaries(
    eu: &ExecutionUnit<RegionedAbsoluteAddr>,
    unpacked_element_widths: &HashMap<AbsoluteAddr, usize>,
) -> Result<(), crate::OptimizationError> {
    for block in eu.blocks.values() {
        for (instruction_index, instruction) in block.instructions.iter().enumerate() {
            let (address, offset, width, operation) = match instruction {
                SIRInstruction::Load(_, address, offset, width) => {
                    (address, offset, *width, "Load")
                }
                SIRInstruction::Store(address, offset, width, ..) => {
                    (address, offset, *width, "Store")
                }
                _ => continue,
            };
            let SIROffset::Static(start) = offset else {
                continue;
            };
            // A frame slot may share its object identity with a state object,
            // but not that object's elements.
            if address.region == crate::ir::FRAME_REGION {
                continue;
            }
            let Some(&element_width) = unpacked_element_widths.get(&address.absolute_addr()) else {
                continue;
            };
            let end = start.checked_add(width).ok_or_else(|| {
                crate::OptimizationError::invariant(
                    "unpacked element boundary verification",
                    format!(
                    "{operation} at b{}/{instruction_index} overflows its unpacked range: address={address:?}, start={start}, width={width}, element_width={element_width}",
                    block.id.0
                    ),
                )
            })?;
            if width != 0 && *start / element_width != end.saturating_sub(1) / element_width {
                return Err(crate::OptimizationError::invariant(
                    "unpacked element boundary verification",
                    format!(
                        "{operation} at b{}/{instruction_index} crosses an unpacked element: address={address:?}, start={start}, width={width}, element_width={element_width}",
                        block.id.0
                    ),
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::disallowed_types,
    reason = "test-only: test passes count their runs on the optimizer's worker threads"
)]
mod tests {
    use super::*;
    use crate::ir::{BasicBlock, BlockId, RegisterId, RegisterType, SIRTerminator, SIRValue};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A pass that counts the units it runs on.
    struct Counting<'a> {
        runs: &'a AtomicUsize,
        handles_calls: bool,
    }

    impl ExecutionUnitPass for Counting<'static> {
        fn name(&self) -> &'static str {
            "counting"
        }

        fn run(&self, _: &mut ExecutionUnit<RegionedAbsoluteAddr>, _: &PassOptions) {
            self.runs.fetch_add(1, Ordering::Relaxed);
        }

        fn handles_calls(&self) -> bool {
            self.handles_calls
        }
    }

    fn unit(calls: bool) -> ExecutionUnit<RegionedAbsoluteAddr> {
        let mut instructions = vec![SIRInstruction::Imm(RegisterId(0), SIRValue::new(0u8))];
        if calls {
            instructions.push(SIRInstruction::Call {
                function: celox_sir::FunctionId(0),
                frame: RegisterId(0),
                args: Vec::new(),
                outputs: Vec::new(),
                dst: None,
                effects: Default::default(),
            });
        }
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
            register_map: [(
                RegisterId(0),
                RegisterType::Bit {
                    width: 32,
                    signed: false,
                },
            )]
            .into_iter()
            .collect(),
        }
    }

    #[test]
    fn mixed_units_keep_their_indices_and_run_exactly_once() {
        let caller = std::thread::current().id();
        for threads in [1, 4] {
            let mut options = PassOptions::default();
            options.optimize_options.set_compile_threads(threads);
            let mut observe = [unit(false), unit(true), unit(false)];
            let mut events = [unit(true), unit(false)];
            let counts = [const { AtomicUsize::new(0) }; 5];
            for_each_unit(
                observe.iter_mut().chain(&mut events),
                &options,
                |index, eu| {
                    if threads == 1 {
                        assert_eq!(std::thread::current().id(), caller);
                    }
                    assert_eq!(makes_calls(eu), index % 2 == 1);
                    counts[index].fetch_add(1, Ordering::Relaxed);
                    eu.blocks.get_mut(&BlockId(0)).unwrap().instructions[0] =
                        SIRInstruction::Imm(RegisterId(0), SIRValue::new(index as u8));
                },
            );
            for (index, eu) in observe.iter().chain(&events).enumerate() {
                assert_eq!(counts[index].load(Ordering::Relaxed), 1);
                assert_eq!(
                    eu.blocks[&BlockId(0)].instructions[0],
                    SIRInstruction::Imm(RegisterId(0), SIRValue::new(index as u8))
                );
            }
        }
    }

    #[test]
    fn a_pass_that_does_not_opt_in_never_sees_a_call() {
        static PLAIN: AtomicUsize = AtomicUsize::new(0);
        static OPTED: AtomicUsize = AtomicUsize::new(0);
        let mut manager = ExecutionUnitPassManager::new();
        manager.add_pass(Counting {
            runs: &PLAIN,
            handles_calls: false,
        });
        manager.add_pass(Counting {
            runs: &OPTED,
            handles_calls: true,
        });
        let options = PassOptions::default();
        manager.run(&mut unit(true), &options);
        assert_eq!(PLAIN.load(Ordering::Relaxed), 0);
        assert_eq!(OPTED.load(Ordering::Relaxed), 1);
        manager.run(&mut unit(false), &options);
        assert_eq!(PLAIN.load(Ordering::Relaxed), 1);
        assert_eq!(OPTED.load(Ordering::Relaxed), 2);
    }
}

#[cfg(test)]
#[path = "../../../../../conformance/optimizer/sir.rs"]
mod formal;
