//! The effects of calls of function units ([`CallEffects`]).
//!
//! A function's effects are those of its body, frame slots excluded, and of
//! the functions it calls, transitively, so recursion reaches a fixpoint.
//! Each strongly connected component shares one summary across all its
//! functions and their calls. Analyses read it instead of the callee's body.

use std::collections::BTreeSet;
use std::hash::Hash;
use std::sync::Arc;

use crate::{CallEffects, ExecutionUnit, HashSet, SIRInstruction, SirProgram};

/// Effects being collected, as sets.
#[derive(Clone, PartialEq, Eq)]
struct Collected<A> {
    reads: BTreeSet<A>,
    writes: BTreeSet<A>,
    triggers: BTreeSet<A>,
    host: crate::HostEffects,
    kernel: bool,
    may_fail: bool,
}

impl<A: Ord> Default for Collected<A> {
    fn default() -> Self {
        Self {
            reads: BTreeSet::new(),
            writes: BTreeSet::new(),
            triggers: BTreeSet::new(),
            host: crate::HostEffects::default(),
            kernel: false,
            may_fail: false,
        }
    }
}

impl<A: Ord + Clone> Collected<A> {
    fn absorb(&mut self, other: &Collected<A>) {
        self.reads.extend(other.reads.iter().cloned());
        self.writes.extend(other.writes.iter().cloned());
        self.triggers.extend(other.triggers.iter().cloned());
        self.host = self.host.union(other.host);
        self.kernel |= other.kernel;
        self.may_fail |= other.may_fail;
    }

    fn into_effects(self) -> CallEffects<A> {
        CallEffects {
            reads: self.reads.into_iter().collect(),
            writes: self.writes.into_iter().collect(),
            triggers: self.triggers.into_iter().collect(),
            host: self.host,
            kernel: self.kernel,
            may_fail: self.may_fail || self.kernel,
        }
    }
}

/// The effects of `unit` itself, not counting the calls it makes, which
/// `callees` receives. `frame` holds the addresses that are frame slots.
fn own_effects<A: Ord + Clone + Hash>(
    unit: &ExecutionUnit<A>,
    frame: &HashSet<&A>,
    callees: &mut Vec<usize>,
) -> Collected<A> {
    let mut collected = Collected::default();
    for block in unit.blocks.values() {
        collected.may_fail |= matches!(block.terminator, crate::SIRTerminator::Error(_));
        for instruction in &block.instructions {
            if let SIRInstruction::Call { function, .. } = instruction {
                callees.push(function.0 as usize);
                continue;
            }
            // Calls get their callee's status from reachable_effects. Include
            // early exits in the body even when the terminator is Return.
            collected.may_fail |= instruction.may_fail();
            if let Some(reads) = instruction.state_reads().objects() {
                for addr in reads {
                    if !frame.contains(addr) {
                        collected.reads.insert(addr.clone());
                    }
                }
            }
            if let Some(access) = instruction.memory_write()
                && !frame.contains(access.addr)
            {
                collected.writes.insert(access.addr.clone());
                let triggers = match instruction {
                    SIRInstruction::Store(_, _, _, _, triggers, _)
                    | SIRInstruction::Commit(_, _, _, _, triggers) => !triggers.is_empty(),
                    _ => false,
                };
                if triggers {
                    collected.triggers.insert(access.addr.clone());
                }
            }
            collected.kernel |= instruction.accesses_unknown_state();
            collected.host = collected.host.union(instruction.host_effects());
        }
    }
    collected
}

/// The effects of each function `f`: its own, `own[f]`, and those of every
/// function it reaches through the calls `callees`, the least fixpoint of
/// growing each function's effects by its callees'. The functions of one
/// strongly connected component of the call graph reach the same ones, so
/// each component's effects are collected once, after those of the
/// components it calls, which are complete then. A call of a function the
/// program has not is no edge.
fn reachable_effects<A: Ord + Clone>(
    own: &[Collected<A>],
    callees: &[Vec<usize>],
) -> Vec<Arc<CallEffects<A>>> {
    // Keep the large ordered sets only once per component. Cloning those
    // sets for every member can dominate the whole program in recursive
    // class libraries.
    let mut effects = Vec::new();
    let mut component_of = vec![usize::MAX; own.len()];
    // The component a component last absorbed, so that one absorbs another
    // once however many of its members call it.
    let mut absorbed: Vec<usize> = Vec::new();
    for (index, component) in components(callees).into_iter().enumerate() {
        for &function in &component {
            component_of[function] = index;
        }
        absorbed.push(index);
        let mut collected = Collected::default();
        for &function in &component {
            collected.absorb(&own[function]);
        }
        for &function in &component {
            for &callee in &callees[function] {
                let Some(&other) = component_of.get(callee) else {
                    continue;
                };
                if absorbed[other] == index {
                    continue;
                }
                absorbed[other] = index;
                collected.absorb(&effects[other]);
            }
        }
        effects.push(collected);
    }
    let summaries: Vec<_> = effects
        .into_iter()
        .map(|effects| Arc::new(effects.into_effects()))
        .collect();
    component_of
        .into_iter()
        .map(|index| Arc::clone(&summaries[index]))
        .collect()
}

/// The strongly connected components of the call graph `callees`, each
/// after every component it calls (Tarjan's algorithm, on a stack of its
/// own: a chain of calls may be deeper than the host stack).
fn components(callees: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let count = callees.len();
    let mut index = vec![usize::MAX; count];
    let mut low = vec![0; count];
    let mut on_stack = vec![false; count];
    let mut stack = Vec::new();
    let mut next = 0;
    let mut components = Vec::new();
    for root in 0..count {
        if index[root] != usize::MAX {
            continue;
        }
        // Each frame is a function and the position of its next callee.
        let mut frames = vec![(root, 0)];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on_stack[root] = true;
        while let Some(&mut (function, ref mut position)) = frames.last_mut() {
            if let Some(&callee) = callees[function].get(*position) {
                *position += 1;
                if callee >= count {
                    continue;
                }
                if index[callee] == usize::MAX {
                    index[callee] = next;
                    low[callee] = next;
                    next += 1;
                    stack.push(callee);
                    on_stack[callee] = true;
                    frames.push((callee, 0));
                } else if on_stack[callee] {
                    low[function] = low[function].min(index[callee]);
                }
                continue;
            }
            frames.pop();
            if let Some(&(caller, _)) = frames.last() {
                low[caller] = low[caller].min(low[function]);
            }
            if low[function] == index[function] {
                let mut component = Vec::new();
                while let Some(member) = stack.pop() {
                    on_stack[member] = false;
                    component.push(member);
                    if member == function {
                        break;
                    }
                }
                components.push(component);
            }
        }
    }
    components
}

impl<EventAddr, StateAddr: Ord + Clone + Hash> SirProgram<EventAddr, StateAddr> {
    /// The effects of a call of each function, by [`crate::FunctionId`].
    pub fn call_effects(&self) -> Vec<CallEffects<StateAddr>> {
        self.shared_call_effects()
            .into_iter()
            .map(Arc::unwrap_or_clone)
            .collect()
    }

    pub(crate) fn shared_call_effects(&self) -> Vec<Arc<CallEffects<StateAddr>>> {
        let frame: HashSet<&StateAddr> = self
            .functions
            .iter()
            .flat_map(|function| &function.frame.slots)
            .map(|slot| &slot.addr)
            .collect();
        let mut callees = vec![Vec::new(); self.functions.len()];
        let own: Vec<Collected<StateAddr>> = self
            .functions
            .iter()
            .zip(&mut callees)
            .map(|(function, callees)| own_effects(&function.unit, &frame, callees))
            .collect();
        reachable_effects(&own, &callees)
    }

    /// Whether the program has function units or calls. Analyses and
    /// transformations that do not handle calls yet are gated on this: they
    /// reject or skip such a program rather than misread its calls.
    pub fn has_calls(&self) -> bool {
        !self.functions.is_empty()
            || self.units().any(|unit| {
                unit.blocks.values().any(|block| {
                    block
                        .instructions
                        .iter()
                        .any(|instruction| matches!(instruction, SIRInstruction::Call { .. }))
                })
            })
    }

    /// Whether every function's effects and every call's are the current
    /// ones, which every consumer of call effects requires: the program was
    /// summarized when it was built and after its function bodies last
    /// changed. Programs without functions always are.
    pub fn calls_summarized(&self) -> bool {
        if self.functions.is_empty() {
            return true;
        }
        let effects = self.shared_call_effects();
        let current = |unit: &ExecutionUnit<StateAddr>| {
            unit.blocks
                .values()
                .flat_map(|block| &block.instructions)
                .all(|instruction| match instruction {
                    SIRInstruction::Call {
                        function,
                        effects: call,
                        ..
                    } => effects.get(function.0 as usize) == Some(call),
                    _ => true,
                })
        };
        self.functions
            .iter()
            .zip(&effects)
            .all(|(function, effects)| function.effects == *effects && current(&function.unit))
            && self.units().all(current)
    }

    /// Compute [`FunctionUnit::effects`](crate::FunctionUnit::effects) of
    /// every function and give each [`SIRInstruction::Call`] its callee's.
    /// Run it whenever function bodies or their calls change.
    pub fn summarize_calls(&mut self) {
        if self.functions.is_empty() {
            return;
        }
        let effects = self.shared_call_effects();
        for (function, effects) in self.functions.iter_mut().zip(&effects) {
            function.effects = effects.clone();
        }
        let mut give = |unit: &mut ExecutionUnit<StateAddr>| {
            for block in unit.blocks.values_mut() {
                for instruction in &mut block.instructions {
                    if let SIRInstruction::Call {
                        function,
                        effects: call,
                        ..
                    } = instruction
                        && let Some(callee) = effects.get(function.0 as usize)
                    {
                        *call = callee.clone();
                    }
                }
            }
        };
        self.units_mut().for_each(&mut give);
        self.functions
            .iter_mut()
            .for_each(|function| give(&mut function.unit));
    }
}

#[cfg(test)]
mod tests {
    /// The fixpoint [`super::reachable_effects`] computes, by growing every
    /// function's effects by its callees' until none changes.
    fn grown_until_fixed(
        own: &[super::Collected<u32>],
        callees: &[Vec<usize>],
    ) -> Vec<super::Collected<u32>> {
        let mut effects = own.to_vec();
        let mut changed = true;
        while changed {
            changed = false;
            for function in 0..effects.len() {
                let mut grown = effects[function].clone();
                for &callee in &callees[function] {
                    if let Some(callee) = effects.get(callee) {
                        grown.absorb(callee);
                    }
                }
                if grown != effects[function] {
                    effects[function] = grown;
                    changed = true;
                }
            }
        }
        effects
    }

    #[test]
    fn reachable_effects_are_the_fixpoint_of_the_calls() {
        // Call graphs with cycles, self calls, shared callees, chains and
        // calls of functions the program has not.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut random = |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound as u64) as usize
        };
        for count in [1, 2, 3, 5, 8, 13, 40, 120] {
            for _ in 0..20 {
                let own: Vec<_> = (0..count)
                    .map(|function| {
                        let mut collected = super::Collected::default();
                        for _ in 0..random(4) {
                            collected.reads.insert(random(64) as u32);
                        }
                        if random(3) == 0 {
                            collected.writes.insert(function as u32);
                        }
                        if random(7) == 0 {
                            collected.triggers.insert(function as u32);
                        }
                        collected.kernel = random(11) == 0;
                        collected.may_fail = random(13) == 0;
                        collected
                    })
                    .collect();
                let callees: Vec<Vec<usize>> = (0..count)
                    .map(|_| (0..random(4)).map(|_| random(count + 1)).collect())
                    .collect();
                assert!(
                    super::reachable_effects(&own, &callees)
                        .into_iter()
                        .map(std::sync::Arc::unwrap_or_clone)
                        .eq(grown_until_fixed(&own, &callees)
                            .into_iter()
                            .map(super::Collected::into_effects)),
                    "{callees:?}"
                );
            }
        }
        // A chain deeper than the host stack would allow a recursive walk.
        let depth = 200_000;
        let own: Vec<_> = (0..depth)
            .map(|function| {
                let mut collected = super::Collected::default();
                if function == depth - 1 {
                    collected.writes.insert(7);
                }
                collected
            })
            .collect();
        let callees: Vec<Vec<usize>> = (0..depth).map(|function| vec![function + 1]).collect();
        let effects = super::reachable_effects(&own, &callees);
        assert!(effects.iter().all(|effects| effects.writes.contains(&7)));
    }

    use crate::{
        BasicBlock, BlockId, CallEffects, ExecutionUnit, FrameLayout, FrameSlot, FunctionId,
        FunctionUnit, RegisterId, RegisterType, SIRInstruction, SIROffset, SIRTerminator,
        SirProgram, TriggerIdWithKind,
    };

    fn call(function: u32) -> SIRInstruction<u32> {
        SIRInstruction::Call {
            function: FunctionId(function),
            frame: RegisterId(0),
            args: Vec::new(),
            outputs: Vec::new(),
            dst: None,
            effects: Default::default(),
        }
    }

    fn unit(instructions: Vec<SIRInstruction<u32>>) -> ExecutionUnit<u32> {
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

    fn function(instructions: Vec<SIRInstruction<u32>>, slot: u32) -> FunctionUnit<u32> {
        FunctionUnit {
            unit: unit(instructions),
            frame: FrameLayout {
                size: 4,
                slots: vec![FrameSlot {
                    addr: slot,
                    offset: 0,
                    width: 32,
                    four_state: false,
                    handle: false,
                    element_width: None,
                }],
            },
            effects: Default::default(),
        }
    }

    fn store(addr: u32, triggers: Vec<TriggerIdWithKind>) -> SIRInstruction<u32> {
        SIRInstruction::Store(
            addr,
            SIROffset::Static(0),
            32,
            RegisterId(0),
            triggers,
            Vec::new(),
        )
    }

    fn load(addr: u32) -> SIRInstruction<u32> {
        SIRInstruction::Load(RegisterId(0), addr, SIROffset::Static(0), 32)
    }

    #[test]
    fn collects_the_effects_of_every_call_reached() {
        let trigger = TriggerIdWithKind {
            id: 0,
            kind: celox_design::DomainKind::Other,
        };
        // fn0 writes 1 and its slot 100, and calls fn1; fn1 reads 2, stores 3
        // with a trigger, and calls fn0 back; fn2 makes a runtime event.
        let mut program = SirProgram::<u32, u32> {
            updates: crate::StateUpdates::from_groups(vec![unit(vec![call(0)])], None, []),
            parallel: None,
            processes: vec![unit(vec![call(2)])],
            functions: vec![
                function(
                    vec![store(1, Vec::new()), store(100, Vec::new()), call(1)],
                    100,
                ),
                function(vec![load(2), store(3, vec![trigger]), call(0)], 101),
                function(
                    vec![SIRInstruction::RuntimeEvent {
                        site_id: 0,
                        args: Vec::new(),
                    }],
                    102,
                ),
            ],
        };
        assert!(program.has_calls() && !program.calls_summarized());
        program.summarize_calls();
        assert!(program.calls_summarized());
        let recursive = CallEffects {
            reads: vec![2],
            writes: vec![1, 3],
            triggers: vec![3],
            // The triggered store of 3 marks trigger bits.
            host: crate::HostEffects {
                triggers: true,
                ..Default::default()
            },
            kernel: false,
            may_fail: false,
        };
        assert_eq!(*program.functions[0].effects, recursive);
        assert_eq!(*program.functions[1].effects, recursive);
        assert!(std::sync::Arc::ptr_eq(
            &program.functions[0].effects,
            &program.functions[1].effects
        ));
        assert_eq!(program.call_effects()[0], recursive);
        assert!(program.functions[2].effects.host.runtime_events);
        // Each call shares its callee's effects.
        let SIRInstruction::Call { effects, .. } =
            &program.updates.observe[0].blocks[&BlockId(0)].instructions[0]
        else {
            unreachable!()
        };
        assert!(std::sync::Arc::ptr_eq(
            effects,
            &program.functions[0].effects
        ));
        program.verify_functions().unwrap();
        program.functions.clear();
        program.updates.observe.clear();
        program.processes.clear();
        assert!(!program.has_calls() && program.calls_summarized());
    }

    /// A function may fail when its body may end in an error, or a function
    /// it calls may fail, or it may reach a native kernel; one that does none
    /// of these may not.
    #[test]
    fn a_call_may_fail_where_its_callees_may() {
        let failing = |instructions| {
            let mut function = function(instructions, 100);
            function
                .unit
                .blocks
                .get_mut(&BlockId(0))
                .unwrap()
                .terminator = SIRTerminator::Error(1);
            function
        };
        let kernel = SIRInstruction::ExternCall {
            dst: None,
            func: crate::extern_abi::NATIVE_KERNEL_CALL_TAG,
            args: Vec::new(),
        };
        // fn0 fails itself, fn1 calls fn0, fn2 calls a native kernel, and
        // fn3 only stores.
        let mut program = SirProgram::<u32, u32> {
            updates: crate::StateUpdates::from_groups(vec![unit(vec![call(1)])], None, []),
            parallel: None,
            processes: Vec::new(),
            functions: vec![
                failing(Vec::new()),
                function(vec![call(0)], 101),
                function(vec![kernel], 102),
                function(vec![store(1, Vec::new())], 103),
            ],
        };
        program.summarize_calls();
        let fails: Vec<bool> = program
            .functions
            .iter()
            .map(|function| function.effects.may_fail)
            .collect();
        assert_eq!(fails, [true, true, true, false]);
        let instruction = &program.updates.observe[0].blocks[&BlockId(0)].instructions[0];
        assert!(instruction.may_fail());
        assert!(!store(1, Vec::new()).may_fail());
    }

    #[test]
    fn fatal_capture_exits_propagate_to_callers() {
        let capture = |fatal_error_code| SIRInstruction::CombCaptureEvent {
            site_id: 7,
            args: vec![],
            fatal_error_code,
            consume_enabled: true,
        };
        let mut program = SirProgram::<u32, u32> {
            updates: crate::StateUpdates::from_groups(vec![unit(vec![call(1)])], None, []),
            parallel: None,
            processes: Vec::new(),
            functions: vec![
                function(vec![capture(Some(17))], 100),
                function(vec![call(0)], 101),
                function(vec![capture(None)], 102),
            ],
        };
        program.summarize_calls();
        assert!(capture(Some(17)).may_fail());
        assert!(!capture(None).may_fail());
        assert!(program.functions[0].effects.may_fail);
        assert!(program.functions[1].effects.may_fail);
        assert!(!program.functions[2].effects.may_fail);
        assert!(program.updates.observe[0].blocks[&BlockId(0)].instructions[0].may_fail());
    }

    #[test]
    fn a_store_feeding_comb_captures_interacts_with_the_host() {
        let captured = SIRInstruction::Store(
            1,
            SIROffset::Static(0),
            32,
            RegisterId(0),
            Vec::new(),
            vec![0],
        );
        let mut program = SirProgram::<u32, u32> {
            updates: crate::StateUpdates::from_groups(vec![unit(vec![call(0)])], None, []),
            parallel: None,
            processes: Vec::new(),
            functions: vec![function(vec![captured], 100)],
        };
        program.summarize_calls();
        assert!(program.functions[0].effects.host.capture_flags);
        assert_eq!(program.functions[0].effects.reads, [1]);
        assert_eq!(program.functions[0].effects.writes, [1]);
    }

    #[test]
    fn trigger_only_store_reads_the_aliased_signal_through_calls() {
        let check = SIRInstruction::Store(
            7,
            SIROffset::Static(0),
            0,
            RegisterId(0),
            vec![TriggerIdWithKind {
                id: 0,
                kind: celox_design::DomainKind::Other,
            }],
            Vec::new(),
        );
        let mut program = SirProgram::<u32, u32> {
            updates: crate::StateUpdates::from_groups(vec![unit(vec![call(0)])], None, []),
            parallel: None,
            processes: Vec::new(),
            functions: vec![function(vec![call(1)], 100), function(vec![check], 101)],
        };
        program.summarize_calls();
        for function in &program.functions {
            assert_eq!(function.effects.reads, [7]);
            assert_eq!(function.effects.triggers, [7]);
        }
    }

    /// A call's host effects are its body's, from the same per-instruction
    /// query as everything else that reads them.
    #[test]
    fn a_call_summarizes_its_body_by_host_effects() {
        let store = |triggers: Vec<TriggerIdWithKind>, sites: Vec<u32>| {
            SIRInstruction::Store(1, SIROffset::Static(0), 32, RegisterId(0), triggers, sites)
        };
        let trigger = TriggerIdWithKind {
            id: 0,
            kind: celox_design::DomainKind::Other,
        };
        let cases = [
            store(vec![trigger], Vec::new()),
            store(Vec::new(), vec![0]),
            SIRInstruction::Commit(1, 2, SIROffset::Static(0), 32, vec![trigger]),
            SIRInstruction::RuntimeEvent {
                site_id: 0,
                args: Vec::new(),
            },
            SIRInstruction::ExternCall {
                dst: None,
                func: 0,
                args: Vec::new(),
            },
            SIRInstruction::ExternCall {
                dst: None,
                func: crate::extern_abi::HEAP_HELPER_ID,
                args: Vec::new(),
            },
            SIRInstruction::ExternCall {
                dst: None,
                func: crate::extern_abi::COVERAGE_HELPER_ID,
                args: Vec::new(),
            },
        ];
        for instruction in cases {
            let expected = instruction.host_effects();
            let mut program = SirProgram::<u32, u32> {
                updates: crate::StateUpdates::from_groups(vec![unit(vec![call(0)])], None, []),
                parallel: None,
                processes: Vec::new(),
                functions: vec![function(vec![instruction], 100)],
            };
            program.summarize_calls();
            assert_eq!(program.functions[0].effects.host, expected);
            let SIRInstruction::Call { .. } =
                &program.updates.observe[0].blocks[&BlockId(0)].instructions[0]
            else {
                unreachable!()
            };
            assert_eq!(
                program.updates.observe[0].blocks[&BlockId(0)].instructions[0].host_effects(),
                expected
            );
        }
    }

    /// A function that only calls the coverage helper is summarized as one
    /// that makes extern calls but no state call, and so is every function
    /// that reaches only such functions; one that also reaches a heap call
    /// makes a state call.
    #[test]
    fn a_summary_tells_coverage_helper_calls_from_state_calls() {
        let helper = |func| SIRInstruction::ExternCall {
            dst: None,
            func,
            args: Vec::new(),
        };
        let coverage = || helper(crate::extern_abi::COVERAGE_HELPER_ID);
        // fn0 samples; fn1 calls fn0; fn2 makes a heap call; fn3 calls fn0
        // and fn2; fn4 calls nothing.
        let mut program = SirProgram::<u32, u32> {
            updates: crate::StateUpdates::from_groups(
                vec![unit(vec![call(1)]), unit(vec![call(3)])],
                None,
                [],
            ),
            parallel: None,
            processes: Vec::new(),
            functions: vec![
                function(vec![coverage(), store(1, Vec::new()), coverage()], 100),
                function(vec![call(0)], 101),
                function(vec![helper(crate::extern_abi::HEAP_HELPER_ID)], 102),
                function(vec![call(0), call(2)], 103),
                function(vec![store(2, Vec::new())], 104),
            ],
        };
        program.summarize_calls();
        let host: Vec<(bool, bool)> = program
            .functions
            .iter()
            .map(|function| {
                let host = function.effects.host;
                (host.extern_calls, host.state_calls)
            })
            .collect();
        assert_eq!(
            host,
            [
                (true, false),
                (true, false),
                (true, true),
                (true, true),
                (false, false)
            ]
        );
        // The state the sampling function stores is still listed.
        assert_eq!(program.functions[1].effects.writes, [1]);
        let effects = |unit: usize| {
            program.updates.observe[unit].blocks[&BlockId(0)].instructions[0].host_effects()
        };
        assert!(effects(0).extern_calls && !effects(0).state_calls);
        assert!(effects(1).extern_calls && effects(1).state_calls);
        program.verify_functions().unwrap();
    }
}
