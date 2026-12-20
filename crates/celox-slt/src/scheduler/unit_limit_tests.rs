//! Cutting a partitioned settle into units at an instruction budget,
//! checked by running the settle in the SIR interpreter.

use super::tests::simple_path;
use super::work::UnitLimits;
use crate::{HashMap, SLTForFoldGroupState, SLTNode, SLTNodeArena};
use celox_design::{BinaryOp, BitAccess, VarAtomBase};
use celox_sir::interp::{InterpError, InterpMachine, ResolvedAccess, StoreSnapshot, execute_unit};
use celox_sir::{ExecutionUnit, SIROffset, SIRValue, TriggerIdWithKind};
use num_bigint::{BigInt, BigUint};
use num_traits::{One, Zero};

const FLAGS: u32 = 99;

/// Memory addressed by bit: each address holds one unbounded value, so a
/// load of a whole partition group's flag bytes sees the stores of each
/// flag byte.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
struct Memory(HashMap<u32, BigUint>);

impl Memory {
    fn read(&self, addr: u32, offset: usize, bits: usize) -> BigUint {
        let value = self.0.get(&addr).cloned().unwrap_or_default();
        (value >> offset) & ((BigUint::one() << bits) - 1u8)
    }

    fn write(&mut self, addr: u32, offset: usize, bits: usize, value: &BigUint) {
        let mask = ((BigUint::one() << bits) - 1u8) << offset;
        let old = self.0.get(&addr).cloned().unwrap_or_default();
        let kept = &old ^ (&old & &mask);
        self.0.insert(addr, kept | ((value << offset) & mask));
    }
}

fn static_offset(access: &ResolvedAccess<'_>) -> Result<usize, InterpError> {
    match access.offset {
        SIROffset::Static(offset) => Ok(*offset),
        other => Err(InterpError::Machine(format!("dynamic offset {other}"))),
    }
}

impl InterpMachine<u32> for Memory {
    fn load(
        &mut self,
        addr: &u32,
        access: ResolvedAccess<'_>,
        bits: usize,
    ) -> Result<SIRValue, InterpError> {
        Ok(SIRValue::new(self.read(
            *addr,
            static_offset(&access)?,
            bits,
        )))
    }

    fn store(
        &mut self,
        addr: &u32,
        access: ResolvedAccess<'_>,
        bits: usize,
        value: &SIRValue,
    ) -> Result<(), InterpError> {
        self.write(*addr, static_offset(&access)?, bits, &value.payload);
        Ok(())
    }

    fn commit(
        &mut self,
        src: &u32,
        dst: &u32,
        access: ResolvedAccess<'_>,
        bits: usize,
    ) -> Result<(), InterpError> {
        let offset = static_offset(&access)?;
        let value = self.read(*src, offset, bits);
        self.write(*dst, offset, bits, &value);
        Ok(())
    }

    fn notify_triggers(
        &mut self,
        _addr: &u32,
        _access: ResolvedAccess<'_>,
        _bits: usize,
        _triggers: &[TriggerIdWithKind],
    ) -> Result<(), InterpError> {
        Ok(())
    }

    fn notify_trigger_only_store(
        &mut self,
        _addr: &u32,
        _triggers: &[TriggerIdWithKind],
    ) -> Result<(), InterpError> {
        Ok(())
    }

    fn capture_store_range(
        &mut self,
        _addr: &u32,
        _access: ResolvedAccess<'_>,
        _bits: usize,
    ) -> Result<StoreSnapshot, InterpError> {
        Ok(StoreSnapshot {
            value_words: Vec::new(),
            mask_words: Vec::new(),
        })
    }

    fn enable_comb_captures(
        &mut self,
        _addr: &u32,
        _access: ResolvedAccess<'_>,
        _bits: usize,
        _before: &StoreSnapshot,
        _sites: &[u32],
    ) -> Result<(), InterpError> {
        Ok(())
    }

    fn emit_runtime_event(&mut self, _site_id: u32, _args: &[SIRValue]) -> Result<(), InterpError> {
        Ok(())
    }

    fn emit_comb_capture_event(
        &mut self,
        _site_id: u32,
        _args: &[SIRValue],
        _fatal_error_code: Option<i64>,
        _consume_enabled: bool,
    ) -> Result<(), InterpError> {
        Ok(())
    }

    fn enable_comb_capture_if_changed(
        &mut self,
        _old: &SIRValue,
        _new: &SIRValue,
        _sites: &[u32],
    ) -> Result<(), InterpError> {
        Ok(())
    }
}

/// The units of a settle copying variable 10 along a chain of `length`
/// variables, one partition per copy, cut at `limits`.
fn chain_settle(length: u32, limits: Option<UnitLimits>) -> Vec<ExecutionUnit<u32>> {
    let mut arena = SLTNodeArena::new();
    let paths = (1..length)
        .map(|step| simple_path(&mut arena, 10 + step, Some(10 + step - 1)))
        .collect();
    let widths = (10..10 + length).map(|id| (id, 8)).collect();
    let result = super::sort_with_unit_limits(
        paths,
        &arena,
        &crate::HashSet::default(),
        &crate::HashMap::default(),
        false,
        &widths,
        &crate::HashMap::default(),
        1,
        Some(super::SettlePartitioning {
            flags: FLAGS,
            target_cost: 1,
            external_readers: crate::HashMap::default(),
            clock_nets: crate::HashSet::default(),
            write_domains: Default::default(),
            profile: None,
        }),
        limits.unwrap_or(UnitLimits::DEFAULT),
        None,
    )
    .unwrap();
    assert_eq!(result.partitions.len(), length as usize - 1);
    result.execution_units
}

fn settle(units: &[ExecutionUnit<u32>], memory: &mut Memory) {
    for unit in units {
        execute_unit(unit, memory, &[], false).unwrap();
    }
}

/// Units cut at a budget, also within the groups of eight partitions that
/// share a flag test, run the settle the uncut unit runs: a full settle,
/// and one that only the input's reader is flagged for, which reaches the
/// end of the chain through the flags its partitions set.
#[test]
fn settles_cut_at_an_instruction_budget_run_like_the_uncut_settle() {
    let length = 24;
    let partitions = length as usize - 1;
    let whole = chain_settle(length, None);
    assert_eq!(whole.len(), 1);
    let cut = chain_settle(
        length,
        Some(UnitLimits {
            blocks: usize::MAX,
            instructions: 20,
        }),
    );
    // Three groups of eight partitions would give at most four units if
    // groups were never cut.
    assert!(cut.len() > 4, "{} units", cut.len());
    let runs = |units: &[ExecutionUnit<u32>]| {
        let mut memory = Memory::default();
        memory.write(10, 0, 8, &BigUint::from(0x5au8));
        memory.write(
            FLAGS,
            celox_design::settle_untracked_flag(partitions) * 8,
            8,
            &BigUint::one(),
        );
        settle(units, &mut memory);
        let full = memory.clone();
        memory.write(
            FLAGS,
            celox_design::settle_untracked_flag(partitions) * 8,
            8,
            &BigUint::zero(),
        );
        memory.write(10, 0, 8, &BigUint::from(0x33u8));
        memory.write(FLAGS, 0, 8, &BigUint::one());
        settle(units, &mut memory);
        (full, memory)
    };
    let (whole_full, whole_woken) = runs(&whole);
    let (cut_full, cut_woken) = runs(&cut);
    assert_eq!(cut_full, whole_full);
    assert_eq!(cut_woken, whole_woken);
    for variable in 10..10 + length {
        assert_eq!(whole_full.read(variable, 0, 8), BigUint::from(0x5au8));
        assert_eq!(whole_woken.read(variable, 0, 8), BigUint::from(0x33u8));
    }
    // Every partition's flag is clear after the settles.
    assert!(whole_woken.read(FLAGS, 0, partitions * 8).is_zero());
}

/// The units of a settle without partitions of `regions` guarded regions:
/// twelve paths each, choosing between two constants on condition `100 + r`.
fn guarded_settle(regions: u32, limits: Option<UnitLimits>) -> Vec<ExecutionUnit<u32>> {
    let mut arena = SLTNodeArena::new();
    let mut paths = Vec::new();
    for region in 0..regions {
        let condition = arena
            .alloc(SLTNode::Input {
                variable: 100 + region,
                signed: false,
                index: Vec::new(),
                access: BitAccess::new(0, 0),
            })
            .unwrap();
        for step in 0..12 {
            let target = region * 12 + step;
            let constant = |arena: &mut SLTNodeArena<u32>, value: u32| {
                arena
                    .alloc(SLTNode::Constant(
                        BigUint::from(value),
                        BigUint::from(0u8),
                        8,
                        false,
                    ))
                    .unwrap()
            };
            let then_expr = constant(&mut arena, target);
            let else_expr = constant(&mut arena, target + 128);
            let expr = arena
                .alloc(SLTNode::Mux {
                    cond: condition,
                    then_expr,
                    else_expr,
                })
                .unwrap();
            let mut path = simple_path(&mut arena, target, None);
            path.expr = expr;
            path.sources = [VarAtomBase::new(100 + region, 0, 0)].into_iter().collect();
            paths.push(path);
        }
    }
    let result = super::sort_with_unit_limits(
        paths,
        &arena,
        &crate::HashSet::default(),
        &crate::HashMap::default(),
        false,
        &crate::HashMap::default(),
        &crate::HashMap::default(),
        1,
        None,
        limits.unwrap_or(UnitLimits::DEFAULT),
        None,
    )
    .unwrap();
    result.execution_units
}

/// A settle of guarded regions is cut between them at a budget, each region
/// kept whole, and runs like the uncut settle.
#[test]
fn settles_of_guarded_regions_are_cut_between_them() {
    let regions = 4;
    let whole = guarded_settle(regions, None);
    assert_eq!(whole.len(), 1);
    let cut = guarded_settle(
        regions,
        Some(UnitLimits {
            blocks: usize::MAX,
            instructions: 20,
        }),
    );
    assert!(cut.len() >= regions as usize, "{} units", cut.len());
    // Each region is one guard: a unit holds whole regions only.
    for unit in &cut {
        let branches = unit
            .blocks
            .values()
            .filter(|block| matches!(block.terminator, celox_sir::SIRTerminator::Branch { .. }))
            .count();
        assert!(branches <= 1, "{branches} guards in one unit");
    }
    for conditions in [0b0000u32, 0b1010, 0b0111, 0b1111] {
        let run = |units: &[ExecutionUnit<u32>]| {
            let mut memory = Memory::default();
            for region in 0..regions {
                memory.write(
                    100 + region,
                    0,
                    1,
                    &BigUint::from((conditions >> region) & 1),
                );
            }
            settle(units, &mut memory);
            memory
        };
        let whole = run(&whole);
        assert_eq!(run(&cut), whole, "conditions {conditions:04b}");
        for target in 0..regions * 12 {
            let chosen = if (conditions >> (target / 12)) & 1 == 1 {
                target
            } else {
                target + 128
            };
            assert_eq!(
                whole.read(target, 0, 8),
                BigUint::from(chosen),
                "target {target}"
            );
        }
    }
}

/// The units of a settle without partitions of `roots` independent exact
/// grouped folds (two projections each) followed by one ordinary path, cut at
/// `limits`.
fn fold_group_settle(roots: u32, limits: Option<UnitLimits>) -> Vec<ExecutionUnit<u32>> {
    let mut arena = SLTNodeArena::new();
    let guard = arena
        .alloc(SLTNode::Constant(
            BigUint::from(1u8),
            BigUint::from(0u8),
            1,
            false,
        ))
        .unwrap();
    let mut paths = Vec::new();
    let mut widths = HashMap::default();

    for root in 0..roots {
        let loop_var = 200 + root;
        let src_a = 100 + root * 2;
        let src_b = 101 + root * 2;
        let dst_a = 10 + root * 2;
        let dst_b = 11 + root * 2;
        widths.insert(src_a, 8);
        widths.insert(src_b, 8);
        widths.insert(dst_a, 8);
        widths.insert(dst_b, 8);

        let input = |arena: &mut SLTNodeArena<u32>, variable: u32| {
            arena
                .alloc(SLTNode::Input {
                    variable,
                    signed: false,
                    index: Vec::new(),
                    access: BitAccess::new(0, 7),
                })
                .unwrap()
        };
        let init_a = input(&mut arena, src_a);
        let init_b = input(&mut arena, src_b);
        let carried_a = input(&mut arena, dst_a);
        let carried_b = input(&mut arena, dst_b);
        let iter = input(&mut arena, loop_var);
        let next_a = arena
            .alloc(SLTNode::Binary(carried_a, BinaryOp::Add, iter))
            .unwrap();
        let next_b = arena
            .alloc(SLTNode::Binary(carried_b, BinaryOp::Xor, carried_a))
            .unwrap();
        let group = arena
            .alloc(SLTNode::ForFoldGroup {
                loop_var,
                loop_width: 8,
                loop_signed: false,
                start: BigInt::from(1),
                step: BigInt::from(1),
                trip_count: 4,
                entry_guard: guard,
                states: vec![
                    SLTForFoldGroupState {
                        target: VarAtomBase::new(dst_a, 0, 7),
                        initial: init_a,
                        update: next_a,
                    },
                    SLTForFoldGroupState {
                        target: VarAtomBase::new(dst_b, 0, 7),
                        initial: init_b,
                        update: next_b,
                    },
                ],
            })
            .unwrap();
        let proj_a = arena
            .alloc(SLTNode::Slice {
                expr: group,
                access: BitAccess::new(8, 15),
            })
            .unwrap();
        let proj_b = arena
            .alloc(SLTNode::Slice {
                expr: group,
                access: BitAccess::new(0, 7),
            })
            .unwrap();

        let mut path_a = simple_path(&mut arena, dst_a, None);
        path_a.expr = proj_a;
        path_a.sources = [VarAtomBase::new(src_a, 0, 7), VarAtomBase::new(src_b, 0, 7)]
            .into_iter()
            .collect();
        let mut path_b = simple_path(&mut arena, dst_b, None);
        path_b.expr = proj_b;
        path_b.sources = [VarAtomBase::new(src_a, 0, 7), VarAtomBase::new(src_b, 0, 7)]
            .into_iter()
            .collect();
        paths.push(path_a);
        paths.push(path_b);
    }

    widths.insert(150, 8);
    widths.insert(50, 8);
    paths.push(simple_path(&mut arena, 50, Some(150)));

    let result = super::sort_with_unit_limits(
        paths,
        &arena,
        &crate::HashSet::default(),
        &crate::HashMap::default(),
        false,
        &widths,
        &crate::HashMap::default(),
        1,
        None,
        limits.unwrap_or(UnitLimits::DEFAULT),
        None,
    )
    .unwrap();
    result.execution_units
}

/// Independent exact grouped folds buffered in the pending fold window are cut
/// between roots at an instruction budget, and work following a flushed run
/// starts a new unit once the budget is reached.
#[test]
fn settles_of_deferred_fold_groups_are_cut_between_roots() {
    let roots = 4;
    let whole = fold_group_settle(roots, None);
    assert_eq!(whole.len(), 1);
    let cut = fold_group_settle(
        roots,
        Some(UnitLimits {
            blocks: usize::MAX,
            instructions: 10,
        }),
    );
    assert_eq!(cut.len(), roots as usize + 1, "{} units", cut.len());
    // Each grouped fold lowers to one entry branch and one loop branch: no unit
    // may accumulate more than one root.
    for unit in &cut {
        let branches = unit
            .blocks
            .values()
            .filter(|block| matches!(block.terminator, celox_sir::SIRTerminator::Branch { .. }))
            .count();
        assert!(branches <= 2, "{branches} branches in one unit");
    }

    let run = |units: &[ExecutionUnit<u32>]| {
        let mut memory = Memory::default();
        for root in 0..roots {
            memory.write(100 + root * 2, 0, 8, &BigUint::from(3u8 + root as u8));
            memory.write(101 + root * 2, 0, 8, &BigUint::from(0x20u8 + root as u8));
        }
        memory.write(150, 0, 8, &BigUint::from(0x77u8));
        settle(units, &mut memory);
        memory
    };
    let whole_mem = run(&whole);
    assert_eq!(run(&cut), whole_mem);
    for root in 0..roots {
        let mut a = (3u8 + root as u8) as u16;
        let mut b = (0x20u8 + root as u8) as u16;
        for iter in 1u16..=4 {
            let next_a = (a + iter) & 0xff;
            let next_b = (b ^ a) & 0xff;
            a = next_a;
            b = next_b;
        }
        assert_eq!(whole_mem.read(10 + root * 2, 0, 8), BigUint::from(a));
        assert_eq!(whole_mem.read(11 + root * 2, 0, 8), BigUint::from(b));
    }
    assert_eq!(whole_mem.read(50, 0, 8), BigUint::from(0x77u8));
}

#[test]
fn clocked_and_combinational_writes_share_nested_selectors() {
    use crate::next_state::{NextStateForm, Publication, ValueRoot, lower_transition};
    let mut arena = SLTNodeArena::new();
    let selects = [100, 101, 102].map(|variable| {
        arena
            .alloc(SLTNode::Input {
                variable,
                signed: false,
                index: Vec::new(),
                access: BitAccess::new(0, 0),
            })
            .unwrap()
    });
    let mut paths = Vec::new();
    let mut form = NextStateForm::default();
    for target in 0..12 {
        let mut path = simple_path(&mut arena, target, None);
        // The narrow leaf must widen at the join for an eight-bit output.
        let mut expr = arena
            .alloc(SLTNode::Constant(
                BigUint::from(target),
                BigUint::zero(),
                4,
                false,
            ))
            .unwrap();
        // The repeated test of the outer predicate is already decided.
        for depth in [0, 0, 1, 2].into_iter().rev() {
            let cond = selects[depth];
            let other = arena
                .alloc(SLTNode::Constant(
                    BigUint::from(target + 16 * (depth as u32 + 1)),
                    BigUint::zero(),
                    8,
                    false,
                ))
                .unwrap();
            expr = arena
                .alloc(SLTNode::Mux {
                    cond,
                    then_expr: expr,
                    else_expr: other,
                })
                .unwrap();
        }
        path.expr = expr;
        path.sources = (100..=102).map(|id| VarAtomBase::new(id, 0, 0)).collect();
        paths.push(path);
        form.roots.push(ValueRoot {
            enable: None,
            target,
            access: BitAccess::new(0, 7),
            value: expr,
        });
    }
    let comb = super::sort_with_unit_limits(
        paths,
        &arena,
        &Default::default(),
        &Default::default(),
        false,
        &Default::default(),
        &Default::default(),
        1,
        None,
        UnitLimits::DEFAULT,
        None,
    )
    .unwrap()
    .execution_units;
    let addr = |id, region| region * 1000 + id;
    let ff = lower_transition(
        &arena,
        &form,
        Publication::Deferred,
        false,
        addr,
        &Default::default(),
    )
    .unwrap();
    for (units, region) in [
        (&comb[..], celox_design::STABLE_REGION),
        (std::slice::from_ref(&ff), celox_design::WORKING_REGION),
    ] {
        let branch_count = units
            .iter()
            .flat_map(|u| u.blocks.values())
            .filter(|b| matches!(b.terminator, celox_sir::SIRTerminator::Branch { .. }))
            .count();
        assert_eq!(branch_count, 3);
        let stores = units
            .iter()
            .flat_map(|unit| unit.blocks.values())
            .flat_map(|block| &block.instructions)
            .filter(|instruction| matches!(instruction, celox_sir::SIRInstruction::Store(..)))
            .count();
        // All nested decisions return their 12 values to one publication site.
        assert_eq!(stores, 2 * 12);
        for bits in 0u32..8 {
            let mut mem = Memory::default();
            for bit in 0..3 {
                mem.write(100 + bit, 0, 1, &BigUint::from((bits >> bit) & 1));
            }
            settle(units, &mut mem);
            for target in 0..12 {
                let value = (0..3)
                    .find(|&b| bits & (1 << b) == 0)
                    .map_or(target, |depth| target + 16 * (depth + 1));
                assert_eq!(mem.read(addr(target, region), 0, 8), BigUint::from(value));
            }
        }
    }
}

#[test]
fn inner_selector_written_by_the_region_is_read_at_each_assignment() {
    check_ordered_reads(true);
}

#[test]
fn merged_decision_keeps_stores_visible_to_later_values() {
    check_ordered_reads(false);
}

fn check_ordered_reads(writes_selector: bool) {
    let mut arena = SLTNodeArena::new();
    let mut load = |variable| {
        arena
            .alloc(SLTNode::Input {
                variable,
                signed: false,
                index: Vec::new(),
                access: BitAccess::new(0, 0),
            })
            .unwrap()
    };
    let outer = load(100);
    let previous = load(1);
    let inner = if writes_selector { previous } else { load(101) };
    let [zero, one, two, three] = [0u8, 1, 2, 3].map(|value| {
        arena
            .alloc(SLTNode::Constant(value.into(), 0u8.into(), 8, false))
            .unwrap()
    });
    // Enough distinct muxes that sharing the inner selector would be profitable.
    // Path 1 changes a value used by path 2.
    let third = if writes_selector {
        (two, three)
    } else {
        (previous, two)
    };
    let mut values = vec![(one, zero), (zero, one), third];
    for value in 4u8..13 {
        let extra = arena
            .alloc(SLTNode::Constant(value.into(), 0u8.into(), 8, false))
            .unwrap();
        values.push((extra, zero));
    }
    let mut paths = Vec::new();
    for (id, (yes, no)) in values.into_iter().enumerate() {
        let selected = arena
            .alloc(SLTNode::Mux {
                cond: inner,
                then_expr: yes,
                else_expr: no,
            })
            .unwrap();
        let mut path = simple_path(&mut arena, id as u32, None);
        path.expr = arena
            .alloc(SLTNode::Mux {
                cond: outer,
                then_expr: selected,
                else_expr: zero,
            })
            .unwrap();
        paths.push(path);
    }
    let mut b = celox_sir::SIRBuilder::new();
    super::emit_scheduled_guard_region(
        &mut crate::SLTToSIRLowerer::new(false),
        &mut b,
        outer,
        &(0..paths.len()).collect::<Vec<_>>(),
        &paths,
        &arena,
        &mut Default::default(),
        &mut Default::default(),
        &Default::default(),
    );
    let unit = b.flush_eu().unwrap();
    unit.verify();
    for old in [0u8, 1] {
        let mut mem = Memory::default();
        mem.write(100, 0, 1, &1u8.into());
        mem.write(101, 0, 1, &old.into());
        mem.write(1, 0, 1, &old.into());
        settle(std::slice::from_ref(&unit), &mut mem);
        assert_eq!(mem.read(0, 0, 8), old.into());
        let expected = if writes_selector {
            2 + old
        } else {
            2 * (1 - old)
        };
        assert_eq!(mem.read(2, 0, 8), expected.into());
    }
}
