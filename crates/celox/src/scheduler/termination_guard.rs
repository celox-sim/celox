//! Pure pre-NBA termination guard extraction for event domains.
//!
//! When an event domain can end the run via `$finish` or an error (`$fatal`,
//! assertion failure), IEEE 1800 and the reference loop require stopping before
//! NBA publication. Running split `eval_only` + `apply` unconditionally on
//! every clock edge pays working-buffer and copy overhead even when the guard
//! is rarely or never taken.
//!
//! When every terminating path in `eval_only` is guarded by pure conditions on
//! pre-NBA `STABLE_REGION` state that `eval_only` never mutates in
//! `STABLE_REGION`, we extract a compact short-circuit predicate:
//! - If the predicate evaluates to `true`, the scheduler takes the split
//!   `eval_only` + `apply` path so any taken `$finish`/error halts before NBA
//!   publication.
//! - If the predicate evaluates to `false`, the domain is statically proven
//!   non-terminating on this edge and runs `eval_apply` directly.

use super::*;

/// Maximum total cloned pure instructions allowed in a single domain's guard.
const MAX_GUARD_INSTRUCTIONS: usize = 64;
/// Maximum total decision branches/switches allowed in a single domain's guard.
const MAX_GUARD_BRANCHES: usize = 16;

/// A pure, non-trapping slice of SIR instructions computing one register value.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PureSlice {
    instructions: Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    types: Vec<(RegisterId, celox_sir::RegisterType)>,
    result: RegisterId,
}

impl PureSlice {
    fn emit(&self, g: &mut Generator<'_>) -> RegisterId {
        let mut remap: HashMap<RegisterId, RegisterId> = HashMap::default();
        for (orig, ty) in &self.types {
            remap.insert(*orig, g.b.alloc_reg(ty.clone()));
        }
        let map = |reg: &RegisterId| remap[reg];
        for inst in &self.instructions {
            let remapped = match inst {
                SIRInstruction::Imm(dst, val) => SIRInstruction::Imm(map(dst), val.clone()),
                SIRInstruction::Binary(dst, lhs, op, rhs) => {
                    SIRInstruction::Binary(map(dst), map(lhs), *op, map(rhs))
                }
                SIRInstruction::Unary(dst, op, src) => {
                    SIRInstruction::Unary(map(dst), *op, map(src))
                }
                SIRInstruction::Load(dst, addr, offset, width) => {
                    SIRInstruction::Load(map(dst), *addr, offset.clone(), *width)
                }
                SIRInstruction::Concat(dst, args) => {
                    SIRInstruction::Concat(map(dst), args.iter().map(map).collect())
                }
                SIRInstruction::Slice(dst, src, bit_offset, width) => {
                    SIRInstruction::Slice(map(dst), map(src), *bit_offset, *width)
                }
                SIRInstruction::Mux(dst, cond, then_val, else_val) => {
                    SIRInstruction::Mux(map(dst), map(cond), map(then_val), map(else_val))
                }
                other => unreachable!("unexpected instruction in pure guard slice: {other:?}"),
            };
            g.b.emit(remapped);
        }
        remap[&self.result]
    }

    fn reads_any(
        &self,
        storage: impl Fn(AbsoluteAddr) -> AbsoluteAddr,
        set: &HashSet<AbsoluteAddr>,
    ) -> bool {
        self.instructions.iter().any(|inst| match inst {
            SIRInstruction::Load(_, addr, _, _) => set.contains(&storage(addr.absolute_addr())),
            _ => false,
        })
    }
}

/// Short-circuit decision tree over pure pre-NBA conditions.
#[derive(Clone, Debug, PartialEq, Eq)]
enum GuardNode {
    False,
    True,
    Branch {
        cond: PureSlice,
        if_true: Box<GuardNode>,
        if_false: Box<GuardNode>,
    },
    Switch {
        selector: PureSlice,
        cases: Vec<(BigUint, GuardNode)>,
        default: Box<GuardNode>,
    },
}

impl GuardNode {
    fn instruction_count(&self) -> usize {
        match self {
            GuardNode::False | GuardNode::True => 0,
            GuardNode::Branch {
                cond,
                if_true,
                if_false,
            } => {
                cond.instructions.len() + if_true.instruction_count() + if_false.instruction_count()
            }
            GuardNode::Switch {
                selector,
                cases,
                default,
            } => {
                selector.instructions.len()
                    + cases
                        .iter()
                        .map(|(_, node)| node.instruction_count())
                        .sum::<usize>()
                    + default.instruction_count()
            }
        }
    }

    fn branch_count(&self) -> usize {
        match self {
            GuardNode::False | GuardNode::True => 0,
            GuardNode::Branch {
                if_true, if_false, ..
            } => 1 + if_true.branch_count() + if_false.branch_count(),
            GuardNode::Switch { cases, default, .. } => {
                1 + cases
                    .iter()
                    .map(|(_, node)| node.branch_count())
                    .sum::<usize>()
                    + default.branch_count()
            }
        }
    }

    fn reads_any(
        &self,
        storage: impl Fn(AbsoluteAddr) -> AbsoluteAddr + Copy,
        set: &HashSet<AbsoluteAddr>,
    ) -> bool {
        match self {
            GuardNode::False | GuardNode::True => false,
            GuardNode::Branch {
                cond,
                if_true,
                if_false,
            } => {
                cond.reads_any(storage, set)
                    || if_true.reads_any(storage, set)
                    || if_false.reads_any(storage, set)
            }
            GuardNode::Switch {
                selector,
                cases,
                default,
            } => {
                selector.reads_any(storage, set)
                    || cases.iter().any(|(_, node)| node.reads_any(storage, set))
                    || default.reads_any(storage, set)
            }
        }
    }

    fn emit(
        &self,
        g: &mut Generator<'_>,
        on_true: celox_sir::BlockId,
        on_false: celox_sir::BlockId,
    ) {
        match self {
            GuardNode::False => {
                g.b.seal_block(SIRTerminator::Jump(on_false, Vec::new()));
            }
            GuardNode::True => {
                g.b.seal_block(SIRTerminator::Jump(on_true, Vec::new()));
            }
            GuardNode::Branch {
                cond,
                if_true,
                if_false,
            } => {
                let cond_reg = cond.emit(g);
                let (tb, emit_true) = target_for_child(g, if_true, on_true, on_false);
                let (fb, emit_false) = target_for_child(g, if_false, on_true, on_false);
                g.b.seal_block(SIRTerminator::Branch {
                    cond: cond_reg,
                    true_block: (tb, Vec::new()),
                    false_block: (fb, Vec::new()),
                });
                if emit_true {
                    g.b.switch_to_block(tb);
                    if_true.emit(g, on_true, on_false);
                }
                if emit_false {
                    g.b.switch_to_block(fb);
                    if_false.emit(g, on_true, on_false);
                }
            }
            GuardNode::Switch {
                selector,
                cases,
                default,
            } => {
                let sel_reg = selector.emit(g);
                let mut switch_cases = Vec::with_capacity(cases.len());
                let mut pending = Vec::new();
                for (value, node) in cases {
                    let (target, needs_emit) = target_for_child(g, node, on_true, on_false);
                    switch_cases.push(celox_sir::SIRSwitchCase {
                        value: value.clone(),
                        target,
                    });
                    if needs_emit {
                        pending.push((target, node));
                    }
                }
                let (default_target, emit_default) =
                    target_for_child(g, default, on_true, on_false);
                g.b.seal_block(SIRTerminator::Switch {
                    selector: sel_reg,
                    cases: switch_cases,
                    default: default_target,
                });
                for (target, node) in pending {
                    g.b.switch_to_block(target);
                    node.emit(g, on_true, on_false);
                }
                if emit_default {
                    g.b.switch_to_block(default_target);
                    default.emit(g, on_true, on_false);
                }
            }
        }
    }
}

fn target_for_child(
    g: &mut Generator<'_>,
    node: &GuardNode,
    on_true: celox_sir::BlockId,
    on_false: celox_sir::BlockId,
) -> (celox_sir::BlockId, bool) {
    match node {
        GuardNode::True => (on_true, false),
        GuardNode::False => (on_false, false),
        GuardNode::Branch { .. } | GuardNode::Switch { .. } => (g.b.new_block(), true),
    }
}

/// Extracted pre-NBA termination guard for a single event domain.
pub(super) struct TerminationGuard {
    units: Vec<GuardNode>,
    /// True if any load in the guard reads a deferred (non-eager)
    /// combinational store.
    pub(super) reads_deferred_comb: bool,
}

impl TerminationGuard {
    /// Attempt to extract a pure pre-NBA guard for `eval_only`.
    ///
    /// Returns `None` if termination is unconditional, depends on a blocking
    /// write or opaque call in `eval_only`, uses unsupported control flow, or
    /// exceeds the instruction/branch budget.
    pub(super) fn extract(
        eval_only: &[Unit],
        apply: &[Unit],
        finish_sites: &HashSet<u32>,
        shared: &HashMap<AbsoluteAddr, AbsoluteAddr>,
        extern_functions: &[celox_design::ExternFunction],
        deferred_comb_stores: &HashSet<AbsoluteAddr>,
    ) -> Option<Self> {
        let storage = |address: AbsoluteAddr| shared.get(&address).copied().unwrap_or(address);

        if apply
            .iter()
            .any(|unit| unit_can_terminate(unit, finish_sites))
        {
            return None;
        }

        // Any blocking write to STABLE_REGION in any unit of `eval_only`
        // invalidates hoisting reads of that storage home before `eval_only`.
        let mut stable_written_homes: HashSet<AbsoluteAddr> = HashSet::default();
        for unit in eval_only {
            for inst in instructions(unit) {
                if makes_opaque_calls(inst, extern_functions)
                    || matches!(inst.state_writes(), celox_sir::StateAccess::Everything)
                {
                    return None;
                }
                for target in written_storage(inst) {
                    if target.region == STABLE_REGION {
                        stable_written_homes.insert(storage(target.absolute_addr()));
                    }
                }
            }
        }

        let mut guards = Vec::new();
        let mut total_instructions = 0usize;
        let mut total_branches = 0usize;
        for unit in eval_only {
            if !unit_can_terminate(unit, finish_sites) {
                continue;
            }
            let guard = extract_unit_guard(unit, finish_sites, &stable_written_homes, storage)?;
            match guard {
                GuardNode::False => continue,
                GuardNode::True => return None,
                node => {
                    total_instructions += node.instruction_count();
                    total_branches += node.branch_count();
                    if total_instructions > MAX_GUARD_INSTRUCTIONS
                        || total_branches > MAX_GUARD_BRANCHES
                    {
                        return None;
                    }
                    guards.push(node);
                }
            }
        }

        if guards.is_empty() {
            return None;
        }

        let reads_deferred_comb = guards
            .iter()
            .any(|node| node.reads_any(storage, deferred_comb_stores));

        Some(Self {
            units: guards,
            reads_deferred_comb,
        })
    }

    /// Emit the guard into `g`, branching to `on_true` when the domain may
    /// terminate (must take split `eval_only` + `apply`) and `on_false` when
    /// it is proven non-terminating (may take `eval_apply`).
    pub(super) fn emit(
        &self,
        g: &mut Generator<'_>,
        on_true: celox_sir::BlockId,
        on_false: celox_sir::BlockId,
    ) {
        for (index, node) in self.units.iter().enumerate() {
            if index + 1 == self.units.len() {
                node.emit(g, on_true, on_false);
            } else {
                let next_unit = g.b.new_block();
                node.emit(g, on_true, next_unit);
                g.b.switch_to_block(next_unit);
            }
        }
    }
}

fn block_can_terminate(
    block: &celox_sir::BasicBlock<RegionedAbsoluteAddr>,
    finish_sites: &HashSet<u32>,
) -> bool {
    matches!(block.terminator, SIRTerminator::Error(_))
        || block.instructions.iter().any(|inst| {
            inst.may_fail()
                || matches!(
                    inst,
                    SIRInstruction::RuntimeEvent { site_id, .. } if finish_sites.contains(site_id)
                )
                || (!finish_sites.is_empty()
                    && inst.call_effects().is_some()
                    && inst.host_effects().runtime_events)
                || matches!(
                    inst,
                    SIRInstruction::CombCaptureEvent {
                        site_id,
                        fatal_error_code,
                        ..
                    } if fatal_error_code.is_some() || finish_sites.contains(site_id)
                )
        })
}

fn unit_can_terminate(unit: &Unit, finish_sites: &HashSet<u32>) -> bool {
    unit.blocks
        .values()
        .any(|block| block_can_terminate(block, finish_sites))
}

fn defined_register(inst: &SIRInstruction<RegionedAbsoluteAddr>) -> Option<RegisterId> {
    match inst {
        SIRInstruction::Imm(dst, _)
        | SIRInstruction::Binary(dst, ..)
        | SIRInstruction::Unary(dst, ..)
        | SIRInstruction::Load(dst, ..)
        | SIRInstruction::Concat(dst, _)
        | SIRInstruction::Slice(dst, ..)
        | SIRInstruction::Mux(dst, ..) => Some(*dst),
        SIRInstruction::ExternCall { dst, .. } | SIRInstruction::Call { dst, .. } => *dst,
        SIRInstruction::Store(..)
        | SIRInstruction::Commit(..)
        | SIRInstruction::RuntimeEvent { .. }
        | SIRInstruction::CombCaptureEvent { .. }
        | SIRInstruction::CombCaptureEnableIfChanged { .. } => None,
    }
}

fn extract_unit_guard(
    unit: &Unit,
    finish_sites: &HashSet<u32>,
    stable_written_homes: &HashSet<AbsoluteAddr>,
    storage: impl Fn(AbsoluteAddr) -> AbsoluteAddr + Copy,
) -> Option<GuardNode> {
    let mut def_map: HashMap<RegisterId, &SIRInstruction<RegionedAbsoluteAddr>> =
        HashMap::default();
    for block in unit.blocks.values() {
        for inst in &block.instructions {
            if let Some(dst) = defined_register(inst) {
                def_map.insert(dst, inst);
            }
        }
    }

    let mut memo: HashMap<celox_sir::BlockId, GuardNode> = HashMap::default();
    let mut visiting: HashSet<celox_sir::BlockId> = HashSet::default();
    let mut ctx = ExtractContext {
        unit,
        finish_sites,
        stable_written_homes,
        def_map: &def_map,
        memo: &mut memo,
        visiting: &mut visiting,
    };
    ctx.guard_for_block(unit.entry_block_id, storage)
}

struct ExtractContext<'a> {
    unit: &'a Unit,
    finish_sites: &'a HashSet<u32>,
    stable_written_homes: &'a HashSet<AbsoluteAddr>,
    def_map: &'a HashMap<RegisterId, &'a SIRInstruction<RegionedAbsoluteAddr>>,
    memo: &'a mut HashMap<celox_sir::BlockId, GuardNode>,
    visiting: &'a mut HashSet<celox_sir::BlockId>,
}

impl ExtractContext<'_> {
    fn guard_for_block(
        &mut self,
        block_id: celox_sir::BlockId,
        storage: impl Fn(AbsoluteAddr) -> AbsoluteAddr + Copy,
    ) -> Option<GuardNode> {
        if let Some(cached) = self.memo.get(&block_id) {
            return Some(cached.clone());
        }
        if !self.visiting.insert(block_id) {
            // Cyclic CFG: bail out conservatively.
            return None;
        }
        let block = self.unit.blocks.get(&block_id)?;
        let result = if block_can_terminate(block, self.finish_sites) {
            Some(GuardNode::True)
        } else {
            match &block.terminator {
                SIRTerminator::Return => Some(GuardNode::False),
                SIRTerminator::Error(_) => Some(GuardNode::True),
                SIRTerminator::Jump(target, args) => {
                    if !args.is_empty() {
                        None
                    } else {
                        self.guard_for_block(*target, storage)
                    }
                }
                SIRTerminator::Branch {
                    cond,
                    true_block: (tb, targs),
                    false_block: (fb, fargs),
                } => {
                    if !targs.is_empty() || !fargs.is_empty() {
                        None
                    } else {
                        let tg = self.guard_for_block(*tb, storage)?;
                        let fg = self.guard_for_block(*fb, storage)?;
                        if tg == fg {
                            Some(tg)
                        } else {
                            let cond_slice = extract_pure_slice(
                                *cond,
                                self.unit,
                                self.def_map,
                                self.stable_written_homes,
                                storage,
                            )?;
                            let node = GuardNode::Branch {
                                cond: cond_slice,
                                if_true: Box::new(tg),
                                if_false: Box::new(fg),
                            };
                            (node.instruction_count() <= MAX_GUARD_INSTRUCTIONS
                                && node.branch_count() <= MAX_GUARD_BRANCHES)
                                .then_some(node)
                        }
                    }
                }
                SIRTerminator::Switch {
                    selector,
                    cases,
                    default,
                } => {
                    let dg = self.guard_for_block(*default, storage)?;
                    let mut case_guards = Vec::with_capacity(cases.len());
                    for case in cases {
                        let cg = self.guard_for_block(case.target, storage)?;
                        case_guards.push((case.value.clone(), cg));
                    }
                    if case_guards.iter().all(|(_, cg)| cg == &dg) {
                        Some(dg)
                    } else {
                        let sel_slice = extract_pure_slice(
                            *selector,
                            self.unit,
                            self.def_map,
                            self.stable_written_homes,
                            storage,
                        )?;
                        case_guards.retain(|(_, cg)| cg != &dg);
                        let node = GuardNode::Switch {
                            selector: sel_slice,
                            cases: case_guards,
                            default: Box::new(dg),
                        };
                        (node.instruction_count() <= MAX_GUARD_INSTRUCTIONS
                            && node.branch_count() <= MAX_GUARD_BRANCHES)
                            .then_some(node)
                    }
                }
            }
        };
        self.visiting.remove(&block_id);
        let node = result?;
        self.memo.insert(block_id, node.clone());
        Some(node)
    }
}

fn extract_pure_slice(
    root: RegisterId,
    unit: &Unit,
    def_map: &HashMap<RegisterId, &SIRInstruction<RegionedAbsoluteAddr>>,
    stable_written_homes: &HashSet<AbsoluteAddr>,
    storage: impl Fn(AbsoluteAddr) -> AbsoluteAddr + Copy,
) -> Option<PureSlice> {
    let mut visited: HashSet<RegisterId> = HashSet::default();
    let mut visiting: HashSet<RegisterId> = HashSet::default();
    let mut instructions = Vec::new();
    let mut types = Vec::new();

    #[allow(clippy::too_many_arguments)]
    fn visit(
        reg: RegisterId,
        unit: &Unit,
        def_map: &HashMap<RegisterId, &SIRInstruction<RegionedAbsoluteAddr>>,
        stable_written_homes: &HashSet<AbsoluteAddr>,
        storage: impl Fn(AbsoluteAddr) -> AbsoluteAddr + Copy,
        visited: &mut HashSet<RegisterId>,
        visiting: &mut HashSet<RegisterId>,
        instructions: &mut Vec<SIRInstruction<RegionedAbsoluteAddr>>,
        types: &mut Vec<(RegisterId, celox_sir::RegisterType)>,
    ) -> Option<()> {
        if visited.contains(&reg) {
            return Some(());
        }
        if !visiting.insert(reg) {
            return None;
        }
        let &inst = def_map.get(&reg)?;
        match inst {
            SIRInstruction::Imm(_, _) => {}
            SIRInstruction::Binary(_, lhs, op, rhs) => {
                if matches!(
                    op,
                    BinaryOp::DivU | BinaryOp::DivS | BinaryOp::RemU | BinaryOp::RemS
                ) {
                    return None;
                }
                visit(
                    *lhs,
                    unit,
                    def_map,
                    stable_written_homes,
                    storage,
                    visited,
                    visiting,
                    instructions,
                    types,
                )?;
                visit(
                    *rhs,
                    unit,
                    def_map,
                    stable_written_homes,
                    storage,
                    visited,
                    visiting,
                    instructions,
                    types,
                )?;
            }
            SIRInstruction::Unary(_, _, src) | SIRInstruction::Slice(_, src, _, _) => {
                visit(
                    *src,
                    unit,
                    def_map,
                    stable_written_homes,
                    storage,
                    visited,
                    visiting,
                    instructions,
                    types,
                )?;
            }
            SIRInstruction::Load(_, addr, offset, _) => {
                if addr.region != STABLE_REGION
                    || offset.is_dynamic()
                    || stable_written_homes.contains(&storage(addr.absolute_addr()))
                {
                    return None;
                }
            }
            SIRInstruction::Concat(_, args) => {
                for &arg in args {
                    visit(
                        arg,
                        unit,
                        def_map,
                        stable_written_homes,
                        storage,
                        visited,
                        visiting,
                        instructions,
                        types,
                    )?;
                }
            }
            SIRInstruction::Mux(_, cond, then_val, else_val) => {
                for arg in [*cond, *then_val, *else_val] {
                    visit(
                        arg,
                        unit,
                        def_map,
                        stable_written_homes,
                        storage,
                        visited,
                        visiting,
                        instructions,
                        types,
                    )?;
                }
            }
            _ => return None,
        }
        visiting.remove(&reg);
        if instructions.len() >= MAX_GUARD_INSTRUCTIONS {
            return None;
        }
        let ty = unit.register_map.get(&reg)?.clone();
        instructions.push(inst.clone());
        types.push((reg, ty));
        visited.insert(reg);
        Some(())
    }

    visit(
        root,
        unit,
        def_map,
        stable_written_homes,
        storage,
        &mut visited,
        &mut visiting,
        &mut instructions,
        &mut types,
    )?;

    Some(PureSlice {
        instructions,
        types,
        result: root,
    })
}
