//! Decision-tree lowering for two-state procedural `case`, `casez`, and
//! `casex` statements with constant labels.
//!
//! Large hardware instruction decoders and FSMs (such as 200+ arm `casez`
//! tables) otherwise lower to linear chains of compare-and-branch blocks.
//! When the selector is a known two-state integral value of width `1..=64`
//! and every label is a static constant pattern, this module plans a
//! multi-level decision tree using `SIRTerminator::Switch` jump tables on
//! shared care-bit slices, shares identical arm/default bodies, and prunes
//! unreachable or trailing default-equivalent arms while preserving exact
//! first-match priority.

use super::*;
use celox_sir::{SIRSwitchCase, SIRValue};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Sentinel body index used inside `DecisionNode::Prefix` to jump to the
/// shared `tail` block when the prefix does not match.
const TAIL_BODY: usize = usize::MAX;

/// Minimum number of case items before attempting decision-tree lowering.
const MIN_DECISION_TREE_ITEMS: usize = 4;

/// Maximum number of active rules for full pairwise subsumption pruning;
/// above this threshold only exact duplicate patterns are pruned so planning
/// stays linear even on huge generated decoders.
const MAX_SUBSUMPTION_SCAN: usize = 128;

/// Sentinel literal string placed in normalized deduplication keys to mark an
/// erased pure unused input argument. Guaranteed never to collide with `None`
/// (an omitted argument whose default may have side effects) or any valid
/// SystemVerilog literal.
const ERASED_ARG_SENTINEL: &str = "$__celox_erased_unused_arg";

#[derive(Clone, Copy, Debug)]
struct CaseRule {
    care_mask: u64,
    value: u64,
    body_idx: usize,
}

#[derive(Debug)]
enum DecisionNode {
    Leaf(usize),
    Branch {
        mask: u64,
        value: u64,
        then_node: Box<DecisionNode>,
        else_node: Box<DecisionNode>,
    },
    Switch {
        lsb: usize,
        width: usize,
        cases: Vec<(u8, DecisionNode)>,
        default: Box<DecisionNode>,
    },
    /// Flat ordered sequence of sub-trees whose `TAIL_BODY` leaves fall
    /// through iteratively to the next stage (or `fallback` after the last
    /// stage), keeping planning and emission stack depth O(sel_width) even
    /// for thousands of rules with disjoint care masks.
    Sequence {
        stages: Vec<DecisionNode>,
        fallback: Box<DecisionNode>,
    },
}

enum StaticLabelConst {
    Fill(char),
    Sized {
        val: BigUint,
        mask: BigUint,
        width: usize,
        signed: bool,
    },
}

enum ParsedPattern {
    Match { care_mask: u64, value: u64 },
    NeverMatches,
}

impl Ff<'_, '_> {
    /// Attempt to lower a procedural `case`/`casez`/`casex` into a multi-level
    /// `Switch`/branch decision tree with shared arm bodies.
    ///
    /// Returns `Ok(None)` without emitting any SIR instructions or blocks if
    /// the statement is not eligible, allowing `exec_case` to fall back to the
    /// general linear lowering.
    pub(super) fn try_exec_case_decision_tree(
        &mut self,
        kind: sv::ir::CaseKind,
        selector: &sv::ir::Expr,
        items: &[sv::ir::CaseItem],
        default: Option<&[sv::ir::Stmt]>,
    ) -> Result<Option<bool>, sv::AnalyzerError> {
        if self.m.four_state
            || self.sites.locations.enabled()
            || !matches!(
                kind,
                sv::ir::CaseKind::Exact | sv::ir::CaseKind::Z | sv::ir::CaseKind::X
            )
            || items.len() < MIN_DECISION_TREE_ITEMS
            || self.m.calls(selector)
            || self.m.expr_is_string(selector)
            || self.m.expr_float_precision(selector).is_some()
        {
            return Ok(None);
        }

        // Reject items with non-value labels, calls, strings, or reals before
        // touching the SLT arena.
        for item in items {
            if item.labels.is_empty() {
                return Ok(None);
            }
            for label in &item.labels {
                let sv::ir::CaseLabel::Value(value) = label else {
                    return Ok(None);
                };
                if self.m.calls(value)
                    || self.m.expr_is_string(value)
                    || self.m.expr_float_precision(value).is_some()
                {
                    return Ok(None);
                }
            }
        }

        // Reject selectors that carry literal unknown bits — or out-of-range
        // constant selects on four-state `logic` vectors whose exact/casex
        // comparison (`EqCase`/`NeCase`) preserves X masks — before `expr_slt`
        // rewrites them through two-state mode.
        let selector_prop = self.propagate(selector);
        if super::super::state_mode::needs_state_mode_rewrite(selector, false)
            || super::super::state_mode::needs_state_mode_rewrite(&selector_prop, false)
        {
            return Ok(None);
        }
        if matches!(kind, sv::ir::CaseKind::Exact | sv::ir::CaseKind::X) {
            for candidate in [selector, &selector_prop] {
                if let Some(rewritten) = super::super::select::out_of_range_constant_selects(
                    candidate,
                    self.m.variables,
                    self.m.name_to_id,
                    self.m.constants,
                    self.m.parameter_types,
                    true,
                    false,
                ) && super::super::state_mode::needs_state_mode_rewrite(&rewritten, false)
                {
                    return Ok(None);
                }
            }
        }

        // Pre-parse every label constant before lowering the selector so we
        // know the exact SystemVerilog comparison context (width & signedness)
        // required by each arm.
        let mut parsed_labels: Vec<Vec<StaticLabelConst>> = Vec::with_capacity(items.len());
        for item in items {
            let mut item_labels = Vec::with_capacity(item.labels.len());
            for label in &item.labels {
                let sv::ir::CaseLabel::Value(value) = label else {
                    return Ok(None);
                };
                let Some(parsed) = self.extract_static_label_const(value) else {
                    return Ok(None);
                };
                item_labels.push(parsed);
            }
            parsed_labels.push(item_labels);
        }

        // Probe the selector's self-determined width in a local arena (no SIR
        // side effects because `!self.m.calls(selector)`).
        let mut arena = SLTNodeArena::new();
        let mut sel_node = self.expr_slt(selector, None, &mut arena)?;
        let sel_self_width = celox_slt::get_width(sel_node, &arena);
        if !(1..=64).contains(&sel_self_width) {
            return Ok(None);
        }
        if !super::super::case_equality::is_known(&mut arena, sel_node).map_err(slt_error)? {
            return Ok(None);
        }
        let sel_self_signed = self.m.expr_signed(&selector_prop);

        // Preserve SystemVerilog comparison context sizing (IEEE 1800-2023
        // 12.5 / 11.6.1): a context-determined selector such as `a + b` widens
        // to the comparison width of each label. Context-independent unsigned
        // selectors (e.g. plain identifiers or part-selects) keep their narrow
        // width; context-determined or signed selectors require every label to
        // agree on one comparison context `(cmp_width, cmp_signed)` and are
        // lowered in that context.
        let (sel_width, sel_signed) = if is_context_independent_selector(&selector_prop)
            && !sel_self_signed
        {
            (sel_self_width, false)
        } else {
            let mut common_ctx: Option<(usize, bool)> = None;
            for item_labels in &parsed_labels {
                for label in item_labels {
                    let ctx = match label {
                        StaticLabelConst::Fill(_) => (sel_self_width, false),
                        StaticLabelConst::Sized { width, signed, .. } => {
                            (sel_self_width.max(*width), sel_self_signed && *signed)
                        }
                    };
                    if let Some(prev) = common_ctx {
                        if prev != ctx {
                            return Ok(None);
                        }
                    } else {
                        common_ctx = Some(ctx);
                    }
                }
            }
            let (cmp_width, cmp_signed) = common_ctx.unwrap_or((sel_self_width, sel_self_signed));
            if !(1..=64).contains(&cmp_width) {
                return Ok(None);
            }
            if cmp_width != sel_self_width || cmp_signed != sel_self_signed {
                arena = SLTNodeArena::new();
                sel_node = self.expr_slt(selector, Some((cmp_width, cmp_signed)), &mut arena)?;
                sel_node = coerce_node_width(&mut arena, sel_node, Some(cmp_width), cmp_signed)
                    .map_err(slt_error)?;
                if !super::super::case_equality::is_known(&mut arena, sel_node)
                    .map_err(slt_error)?
                {
                    return Ok(None);
                }
            }
            (cmp_width, cmp_signed)
        };
        let sel_mask = mask_for_width(sel_width);

        // Deduplicate arm bodies (including `default` at index 0) so identical
        // arms such as repeated illegal-opcode handlers — or calls to inlined
        // tasks that differ only in unused pure input arguments — share one
        // SIR block.
        let default_stmts: &[sv::ir::Stmt] = default.unwrap_or(&[]);
        let mut referenced_cache: HashMap<String, Option<HashSet<String>>> = HashMap::default();
        let mut unique_bodies: Vec<&[sv::ir::Stmt]> = vec![default_stmts];
        let mut unique_keys: Vec<Vec<sv::ir::Stmt>> =
            vec![self.normalize_block_for_dedup(default_stmts, &mut referenced_cache)];
        let mut rules: Vec<CaseRule> = Vec::with_capacity(items.len());

        for (item, item_labels) in items.iter().zip(&parsed_labels) {
            let body_slice = item.body.as_slice();
            let key = self.normalize_block_for_dedup(body_slice, &mut referenced_cache);
            let body_idx = match unique_keys.iter().position(|k| *k == key) {
                Some(idx) => idx,
                None => {
                    let idx = unique_bodies.len();
                    unique_bodies.push(body_slice);
                    unique_keys.push(key);
                    idx
                }
            };
            for label in item_labels {
                let Some(parsed) =
                    parse_static_case_pattern(kind, label, sel_width, sel_signed, sel_mask)
                else {
                    return Ok(None);
                };
                if let ParsedPattern::Match { care_mask, value } = parsed {
                    rules.push(CaseRule {
                        care_mask,
                        value,
                        body_idx,
                    });
                }
            }
        }

        // Plan the decision tree purely in memory before emitting any SIR.
        let tree = plan_node(&rules, 0, 0, sel_mask, sel_width);

        // Collect the exact set of reachable body indices so unreachable arms
        // (or an unreachable default in an exhaustive case) are never lowered.
        let mut reachable = vec![false; unique_bodies.len()];
        collect_reachable_bodies(&tree, &mut reachable);

        // Fast path: if the tree collapses to a single unconditional body,
        // execute it directly without evaluating the selector or creating a
        // join block.
        if let DecisionNode::Leaf(body_idx) = tree {
            return Ok(Some(self.exec_block(unique_bodies[body_idx])?));
        }

        // Lower the selector once in the entry block.
        let sel_reg = self.lower_slt(&arena, sel_node)?;
        debug_assert_eq!(self.b.register(&sel_reg).width(), sel_width);

        // Allocate one SIR block per reachable unique body and a shared join.
        let join = self.b.new_block();
        let mut body_blocks: Vec<Option<BlockId>> = vec![None; unique_bodies.len()];
        for (idx, is_live) in reachable.iter().enumerate() {
            if *is_live {
                body_blocks[idx] = Some(self.b.new_block());
            }
        }

        // Emit the decision tree starting in the current block.
        self.emit_decision_node(&tree, sel_reg, sel_width, sel_mask, &body_blocks, None);

        // Lower each reachable unique body once.
        let mut any_falls = false;
        for (idx, stmts) in unique_bodies.iter().enumerate() {
            let Some(block) = body_blocks[idx] else {
                continue;
            };
            self.b.switch_to_block(block);
            if self.exec_block(stmts)? {
                any_falls = true;
                self.jump(join);
            }
        }

        self.b.switch_to_block(join);
        if !any_falls {
            self.b.seal_block(SIRTerminator::Return);
            return Ok(Some(false));
        }
        Ok(Some(true))
    }

    fn extract_static_label_const(&self, expr: &sv::ir::Expr) -> Option<StaticLabelConst> {
        let expr = if self.scope.overlay.is_empty() {
            std::borrow::Cow::Borrowed(expr)
        } else {
            std::borrow::Cow::Owned(self.propagate(expr))
        };

        match expr.as_ref() {
            sv::ir::Expr::Literal(text) => {
                if let Some(fill) = unbased_fill_literal(text) {
                    match fill {
                        '0' | '1' => Some(StaticLabelConst::Fill(fill)),
                        _ => None,
                    }
                } else {
                    let lit = sv::typecheck::parse_integral_literal(text)?;
                    Some(StaticLabelConst::Sized {
                        val: lit.value,
                        mask: lit.mask,
                        width: lit.width,
                        signed: lit.signed,
                    })
                }
            }
            sv::ir::Expr::Ident(name) if !self.m.name_to_id.contains_key(name) => {
                let &raw = self.m.constants.get(name)?;
                let (width, signed) = self
                    .m
                    .parameter_types
                    .get(name)
                    .copied()
                    .unwrap_or((32, false));
                Some(StaticLabelConst::Sized {
                    val: parameter_value_bits(raw, width),
                    mask: BigUint::zero(),
                    width,
                    signed,
                })
            }
            _ => None,
        }
    }

    fn normalize_block_for_dedup(
        &mut self,
        stmts: &[sv::ir::Stmt],
        referenced_cache: &mut HashMap<String, Option<HashSet<String>>>,
    ) -> Vec<sv::ir::Stmt> {
        stmts
            .iter()
            .map(|stmt| self.normalize_stmt_for_dedup(stmt, referenced_cache))
            .collect()
    }

    fn normalize_stmt_for_dedup(
        &mut self,
        stmt: &sv::ir::Stmt,
        referenced_cache: &mut HashMap<String, Option<HashSet<String>>>,
    ) -> sv::ir::Stmt {
        match stmt {
            sv::ir::Stmt::Block { id, body } => sv::ir::Stmt::Block {
                id: *id,
                body: self.normalize_block_for_dedup(body, referenced_cache),
            },
            sv::ir::Stmt::Call {
                name,
                args,
                arg_order,
            } => {
                let Some((declaration, sub)) = self
                    .m
                    .subroutines
                    .resolve(name)
                    .map(|(decl, sub)| (decl, Arc::clone(sub)))
                else {
                    return stmt.clone();
                };
                if args.len() > sub.params.len()
                    || sub.defaults_read_object(args)
                    || self.call_stack.active_calls.iter().any(|c| c == name)
                    || self
                        .m
                        .out_of_line()
                        .is_some_and(|functions| functions.retained.contains(&declaration))
                {
                    return stmt.clone();
                }
                let referenced = referenced_cache
                    .entry(name.clone())
                    .or_insert_with(|| Some(procedural::subroutine_referenced_names(&sub)));
                let Some(referenced) = referenced.as_ref() else {
                    return stmt.clone();
                };

                let mut norm_args = args.clone();
                let mut norm_order = arg_order.clone();
                let mut changed = false;
                for (position, param) in sub.params.iter().enumerate() {
                    if !param.direction.is_read()
                        || param.direction.is_reference()
                        || param.direction.is_written()
                        || !param.leaves.is_empty()
                        || param.r#type.is_dpi_sized_formal()
                        || (sub.class_member && position == 0)
                        || !sub.automatic_locals.contains(&param.name)
                        || !self
                            .m
                            .id(&param.name)
                            .is_some_and(|id| self.m.is_hidden(id))
                        || referenced.contains(&param.name)
                    {
                        continue;
                    }
                    let Ok(Some(actual)) = sub.actual(position, args, false) else {
                        continue;
                    };
                    if procedural::expr_calls(&actual, &mut |_| true)
                        || !tagged_actual_guards(&actual).is_empty()
                    {
                        continue;
                    }
                    // Replace erased pure unused arguments (including omitted
                    // arguments with pure defaults) with a distinct sentinel
                    // so they never collide with an omitted argument (`None`)
                    // whose default has side effects.
                    if norm_args.len() <= position {
                        norm_args.resize(position + 1, None);
                    }
                    norm_args[position] =
                        Some(sv::ir::Expr::Literal(ERASED_ARG_SENTINEL.to_string()));
                    changed = true;
                    if !norm_order.is_empty() {
                        let before = norm_order.len();
                        norm_order.retain(|&pos| pos != position);
                        if norm_order.len() != before {
                            changed = true;
                        }
                    }
                }
                if changed {
                    sv::ir::Stmt::Call {
                        name: name.clone(),
                        args: norm_args,
                        arg_order: norm_order,
                    }
                } else {
                    stmt.clone()
                }
            }
            _ => stmt.clone(),
        }
    }

    fn emit_decision_node(
        &mut self,
        node: &DecisionNode,
        sel_reg: RegisterId,
        sel_width: usize,
        sel_mask: u64,
        body_blocks: &[Option<BlockId>],
        tail_block: Option<BlockId>,
    ) {
        let resolve_leaf = |body_idx: usize| -> BlockId {
            if body_idx == TAIL_BODY {
                tail_block.expect("TAIL_BODY requires an active tail block")
            } else {
                body_blocks[body_idx].expect("reachable body block must be allocated")
            }
        };

        match node {
            DecisionNode::Leaf(body_idx) => {
                self.jump(resolve_leaf(*body_idx));
            }
            DecisionNode::Sequence { stages, fallback } => {
                for stage in stages {
                    if !contains_body(stage, TAIL_BODY) {
                        self.emit_decision_node(
                            stage,
                            sel_reg,
                            sel_width,
                            sel_mask,
                            body_blocks,
                            tail_block,
                        );
                        return;
                    }
                    let next_stage = self.b.new_block();
                    self.emit_decision_node(
                        stage,
                        sel_reg,
                        sel_width,
                        sel_mask,
                        body_blocks,
                        Some(next_stage),
                    );
                    self.b.switch_to_block(next_stage);
                }
                self.emit_decision_node(
                    fallback,
                    sel_reg,
                    sel_width,
                    sel_mask,
                    body_blocks,
                    tail_block,
                );
            }
            DecisionNode::Branch {
                mask,
                value,
                then_node,
                else_node,
            } => {
                let lhs = if *mask == sel_mask {
                    sel_reg
                } else {
                    let mask_reg = self.b.alloc_bit(sel_width, false);
                    self.b
                        .emit(SIRInstruction::Imm(mask_reg, SIRValue::new(*mask)));
                    let masked = self.b.alloc_bit(sel_width, false);
                    self.b.emit(SIRInstruction::Binary(
                        masked,
                        sel_reg,
                        BinaryOp::And,
                        mask_reg,
                    ));
                    masked
                };
                let val_reg = self.b.alloc_bit(sel_width, false);
                self.b
                    .emit(SIRInstruction::Imm(val_reg, SIRValue::new(*value)));
                let cond = self.b.alloc_bit(1, false);
                self.b
                    .emit(SIRInstruction::Binary(cond, lhs, BinaryOp::Eq, val_reg));

                let (then_block, emit_then) = match then_node.as_ref() {
                    DecisionNode::Leaf(body_idx) => (resolve_leaf(*body_idx), false),
                    _ => (self.b.new_block(), true),
                };
                let (else_block, emit_else) = match else_node.as_ref() {
                    DecisionNode::Leaf(body_idx) => (resolve_leaf(*body_idx), false),
                    _ => (self.b.new_block(), true),
                };
                self.b.seal_block(SIRTerminator::Branch {
                    cond,
                    true_block: (then_block, Vec::new()),
                    false_block: (else_block, Vec::new()),
                });
                if emit_then {
                    self.b.switch_to_block(then_block);
                    self.emit_decision_node(
                        then_node,
                        sel_reg,
                        sel_width,
                        sel_mask,
                        body_blocks,
                        tail_block,
                    );
                }
                if emit_else {
                    self.b.switch_to_block(else_block);
                    self.emit_decision_node(
                        else_node,
                        sel_reg,
                        sel_width,
                        sel_mask,
                        body_blocks,
                        tail_block,
                    );
                }
            }
            DecisionNode::Switch {
                lsb,
                width,
                cases,
                default,
            } => {
                let slice_reg = if *lsb == 0 && *width == sel_width {
                    sel_reg
                } else {
                    let r = self.b.alloc_bit(*width, false);
                    self.b.emit(SIRInstruction::Slice(r, sel_reg, *lsb, *width));
                    r
                };

                let mut sir_cases = Vec::with_capacity(cases.len());
                let mut pending: Vec<(BlockId, &DecisionNode)> = Vec::new();
                for (val, child) in cases {
                    let target = match child {
                        DecisionNode::Leaf(body_idx) => resolve_leaf(*body_idx),
                        _ => {
                            let b = self.b.new_block();
                            pending.push((b, child));
                            b
                        }
                    };
                    sir_cases.push(SIRSwitchCase {
                        value: BigUint::from(*val),
                        target,
                    });
                }

                // When every value in `0..(1 << width)` is explicitly covered,
                // promote the most frequent target to `Switch::default` so no
                // unreachable fallback block is referenced.
                let domain_size = 1usize << *width;
                let default_target = if sir_cases.len() == domain_size {
                    let mut counts: BTreeMap<BlockId, usize> = BTreeMap::new();
                    for c in &sir_cases {
                        *counts.entry(c.target).or_insert(0) += 1;
                    }
                    let promoted = counts
                        .into_iter()
                        .max_by_key(|&(_, count)| count)
                        .expect("non-empty switch")
                        .0;
                    sir_cases.retain(|c| c.target != promoted);
                    promoted
                } else {
                    match default.as_ref() {
                        DecisionNode::Leaf(body_idx) => resolve_leaf(*body_idx),
                        _ => {
                            let b = self.b.new_block();
                            pending.push((b, default.as_ref()));
                            b
                        }
                    }
                };

                self.b.seal_block(SIRTerminator::Switch {
                    selector: slice_reg,
                    cases: sir_cases,
                    default: default_target,
                });

                for (block, child) in pending {
                    self.b.switch_to_block(block);
                    self.emit_decision_node(
                        child,
                        sel_reg,
                        sel_width,
                        sel_mask,
                        body_blocks,
                        tail_block,
                    );
                }
            }
        }
    }
}

/// True if the expression's evaluated value does not depend on an enclosing
/// comparison width or signedness context (IEEE 1800-2023 Table 11-21).
fn is_context_independent_selector(expr: &sv::ir::Expr) -> bool {
    match expr {
        sv::ir::Expr::Ident(_)
        | sv::ir::Expr::Select { .. }
        | sv::ir::Expr::Resize { .. }
        | sv::ir::Expr::Concat(_)
        | sv::ir::Expr::RepeatConcat { .. } => true,
        sv::ir::Expr::Literal(text) => unbased_fill_literal(text).is_none(),
        _ => false,
    }
}

fn parse_static_case_pattern(
    kind: sv::ir::CaseKind,
    label: &StaticLabelConst,
    sel_width: usize,
    sel_signed: bool,
    sel_mask: u64,
) -> Option<ParsedPattern> {
    let (val, mask, width, signed) = match label {
        StaticLabelConst::Fill('0') => (
            std::borrow::Cow::Owned(BigUint::zero()),
            std::borrow::Cow::Owned(BigUint::zero()),
            sel_width,
            false,
        ),
        StaticLabelConst::Fill('1') => (
            std::borrow::Cow::Owned(BigUint::from(sel_mask)),
            std::borrow::Cow::Owned(BigUint::zero()),
            sel_width,
            false,
        ),
        StaticLabelConst::Fill(_) => return None,
        StaticLabelConst::Sized {
            val,
            mask,
            width,
            signed,
        } => (
            std::borrow::Cow::Borrowed(val),
            std::borrow::Cow::Borrowed(mask),
            *width,
            *signed,
        ),
    };

    if width == 0 {
        return None;
    }

    if width == sel_width {
        let val_u64 = val.to_u64()? & sel_mask;
        let mask_u64 = mask.to_u64()? & sel_mask;
        return match kind {
            sv::ir::CaseKind::Exact => {
                if mask_u64 != 0 {
                    Some(ParsedPattern::NeverMatches)
                } else {
                    Some(ParsedPattern::Match {
                        care_mask: sel_mask,
                        value: val_u64,
                    })
                }
            }
            sv::ir::CaseKind::Z => {
                // Preserve exact `exec_case` behavior if a `casez` label
                // contains an explicit `x` bit (`mask & val != 0`).
                if (mask_u64 & val_u64) != 0 {
                    return None;
                }
                let care_mask = sel_mask & !mask_u64;
                Some(ParsedPattern::Match {
                    care_mask,
                    value: val_u64 & care_mask,
                })
            }
            sv::ir::CaseKind::X => {
                let care_mask = sel_mask & !mask_u64;
                Some(ParsedPattern::Match {
                    care_mask,
                    value: val_u64 & care_mask,
                })
            }
            sv::ir::CaseKind::Inside => None,
        };
    }

    if width < sel_width {
        // Avoid X/Z MSB fill (IEEE 1800-2023 5.7.1) and signed extension
        // subtleties by only accepting known unsigned-extended constants.
        if !mask.is_zero() || (signed && sel_signed) {
            return None;
        }
        let val_u64 = val.to_u64()? & sel_mask;
        return Some(ParsedPattern::Match {
            care_mask: sel_mask,
            value: val_u64,
        });
    }

    // `width > sel_width` (commonly unsized 32-bit integer literals like
    // `0:`, `1:` or enum/localparam constants against a narrower unsigned
    // selector). Selector zero-extends to `width`.
    if sel_signed || !mask.is_zero() {
        return None;
    }
    if !(&*val >> sel_width).is_zero() {
        return Some(ParsedPattern::NeverMatches);
    }
    let val_u64 = val.to_u64()? & sel_mask;
    Some(ParsedPattern::Match {
        care_mask: sel_mask,
        value: val_u64,
    })
}

fn mask_for_width(width: usize) -> u64 {
    if width >= 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    }
}

/// Minimum distinct non-default bucket count required before emitting a
/// `2^width`-entry jump table, avoiding sparse tables for 2-3 arms.
fn min_switch_buckets(width: usize) -> usize {
    match width {
        0 | 1 => usize::MAX,
        2..=4 => 3,
        5 => 4,
        6 => 5,
        7 => 6,
        8 => 8,
        _ => usize::MAX,
    }
}

fn plan_node(
    rules: &[CaseRule],
    known_mask: u64,
    fallback_body: usize,
    sel_mask: u64,
    sel_width: usize,
) -> DecisionNode {
    let mut active: Vec<CaseRule> = Vec::with_capacity(rules.len());
    let mut effective_fallback = fallback_body;
    let mut exact_seen = HashSet::default();

    for &rule in rules {
        let rem_care = rule.care_mask & !known_mask;
        let rem_val = rule.value & rem_care;
        if rem_care == 0 {
            effective_fallback = rule.body_idx;
            break;
        }
        if !exact_seen.insert((rem_care, rem_val)) {
            continue;
        }
        if active.len() <= MAX_SUBSUMPTION_SCAN
            && active.iter().any(|prev| {
                (prev.care_mask & rem_care) == prev.care_mask
                    && (rem_val & prev.care_mask) == prev.value
            })
        {
            continue;
        }
        active.push(CaseRule {
            care_mask: rem_care,
            value: rem_val,
            body_idx: rule.body_idx,
        });
    }

    merge_same_body_cubes(&mut active);
    if let Some(pos) = active.iter().position(|rule| rule.care_mask == 0) {
        effective_fallback = active[pos].body_idx;
        active.truncate(pos);
    }

    while active
        .last()
        .is_some_and(|rule| rule.body_idx == effective_fallback)
    {
        active.pop();
    }

    if active.is_empty() {
        return DecisionNode::Leaf(effective_fallback);
    }

    if active.len() <= 3 {
        return build_linear_chain(&active, effective_fallback);
    }

    let remaining_bits = sel_mask & !known_mask;
    let common_care = active
        .iter()
        .fold(remaining_bits, |acc, rule| acc & rule.care_mask);

    if common_care == 0 {
        // Partition disjoint-care rules iteratively into flat stages so
        // adversarial alternating care masks never recurse linearly or copy
        // shrinking rule tails quadratically.
        let mut stages = Vec::new();
        let mut cursor = 0usize;
        while cursor < active.len() {
            let mut prefix_care = remaining_bits;
            let mut prefix_len = 0usize;
            for rule in &active[cursor..] {
                let next_care = prefix_care & rule.care_mask;
                if next_care == 0 {
                    break;
                }
                prefix_care = next_care;
                prefix_len += 1;
            }
            if prefix_len >= MIN_DECISION_TREE_ITEMS {
                let stage = plan_node(
                    &active[cursor..cursor + prefix_len],
                    known_mask,
                    TAIL_BODY,
                    sel_mask,
                    sel_width,
                );
                let reaches_tail = contains_body(&stage, TAIL_BODY);
                stages.push(stage);
                if !reaches_tail {
                    if stages.len() == 1 {
                        return stages.pop().unwrap();
                    }
                    return DecisionNode::Sequence {
                        stages,
                        fallback: Box::new(DecisionNode::Leaf(effective_fallback)),
                    };
                }
                cursor += prefix_len;
            } else {
                let rule = active[cursor];
                stages.push(DecisionNode::Branch {
                    mask: rule.care_mask,
                    value: rule.value,
                    then_node: Box::new(DecisionNode::Leaf(rule.body_idx)),
                    else_node: Box::new(DecisionNode::Leaf(TAIL_BODY)),
                });
                cursor += 1;
            }
        }
        return DecisionNode::Sequence {
            stages,
            fallback: Box::new(DecisionNode::Leaf(effective_fallback)),
        };
    }

    let first_val = active[0].value;
    let diff_bits = active
        .iter()
        .fold(0u64, |acc, rule| acc | (rule.value ^ first_val))
        & common_care;

    // All active rules require the exact same bit values across `common_care`.
    // Test `common_care` once, then refine the remaining bits.
    if diff_bits == 0 {
        let then_node = plan_node(
            &active,
            known_mask | common_care,
            effective_fallback,
            sel_mask,
            sel_width,
        );
        return DecisionNode::Branch {
            mask: common_care,
            value: first_val & common_care,
            then_node: Box::new(then_node),
            else_node: Box::new(DecisionNode::Leaf(effective_fallback)),
        };
    }

    // Try a contiguous 2..=8-bit slice inside `common_care` for a jump table.
    if let Some((best_lsb, best_width)) = best_switch_slice(&active, common_care, sel_width) {
        let slice_mask = mask_for_width(best_width) << best_lsb;
        let mut buckets: BTreeMap<u8, Vec<CaseRule>> = BTreeMap::new();
        for &rule in &active {
            let key = ((rule.value >> best_lsb) & mask_for_width(best_width)) as u8;
            buckets.entry(key).or_default().push(rule);
        }
        let mut cases = Vec::with_capacity(buckets.len());
        for (key, bucket_rules) in buckets {
            let child = plan_node(
                &bucket_rules,
                known_mask | slice_mask,
                effective_fallback,
                sel_mask,
                sel_width,
            );
            if !matches!(child, DecisionNode::Leaf(b) if b == effective_fallback) {
                cases.push((key, child));
            }
        }
        if cases.is_empty() {
            return DecisionNode::Leaf(effective_fallback);
        }
        if cases.len() == (1usize << best_width)
            && let DecisionNode::Leaf(first_body) = cases[0].1
            && cases
                .iter()
                .all(|(_, child)| matches!(child, DecisionNode::Leaf(b) if *b == first_body))
        {
            return DecisionNode::Leaf(first_body);
        }
        if cases.len() >= min_switch_buckets(best_width) || cases.len() == (1usize << best_width) {
            return DecisionNode::Switch {
                lsb: best_lsb,
                width: best_width,
                cases,
                default: Box::new(DecisionNode::Leaf(effective_fallback)),
            };
        }
    }

    // Fall back to the most balanced 1-bit split inside `diff_bits`.
    let mut best_bit = diff_bits.trailing_zeros() as usize;
    let mut best_max = usize::MAX;
    let mut bits = diff_bits;
    while bits != 0 {
        let bit = bits.trailing_zeros() as usize;
        bits &= bits - 1;
        let bit_mask = 1u64 << bit;
        let ones = active
            .iter()
            .filter(|rule| (rule.value & bit_mask) != 0)
            .count();
        let zeros = active.len() - ones;
        let max_side = ones.max(zeros);
        if max_side < best_max {
            best_max = max_side;
            best_bit = bit;
        }
    }

    let bit_mask = 1u64 << best_bit;
    let mut ones = Vec::new();
    let mut zeros = Vec::new();
    for &rule in &active {
        if (rule.value & bit_mask) != 0 {
            ones.push(rule);
        } else {
            zeros.push(rule);
        }
    }
    let then_node = plan_node(
        &ones,
        known_mask | bit_mask,
        effective_fallback,
        sel_mask,
        sel_width,
    );
    let else_node = plan_node(
        &zeros,
        known_mask | bit_mask,
        effective_fallback,
        sel_mask,
        sel_width,
    );
    if let (DecisionNode::Leaf(a), DecisionNode::Leaf(b)) = (&then_node, &else_node)
        && a == b
    {
        return DecisionNode::Leaf(*a);
    }
    DecisionNode::Branch {
        mask: bit_mask,
        value: bit_mask,
        then_node: Box::new(then_node),
        else_node: Box::new(else_node),
    }
}

/// Iteratively merge pairs of same-body rules whose patterns have identical
/// `care_mask` and differ in exactly one bit, whenever no intervening rule
/// with a different body overlaps the hoisted second rule.
fn merge_same_body_cubes(active: &mut Vec<CaseRule>) {
    if active.len() < 2 || active.len() > 256 {
        return;
    }
    loop {
        let mut merged_any = false;
        let mut i = 0;
        while i < active.len() {
            let r1 = active[i];
            let mut found = None;
            for j in (i + 1)..active.len() {
                let r2 = active[j];
                if r2.body_idx != r1.body_idx || r2.care_mask != r1.care_mask {
                    continue;
                }
                let diff = r1.value ^ r2.value;
                if !diff.is_power_of_two() {
                    continue;
                }
                let blocked = active[(i + 1)..j].iter().any(|mid| {
                    mid.body_idx != r1.body_idx
                        && ((mid.value ^ r2.value) & (mid.care_mask & r2.care_mask)) == 0
                });
                if !blocked {
                    found = Some((j, diff));
                    break;
                }
            }
            if let Some((j, diff)) = found {
                active[i].care_mask &= !diff;
                active[i].value &= !diff;
                active.remove(j);
                merged_any = true;
            } else {
                i += 1;
            }
        }
        if !merged_any {
            break;
        }
    }
}

fn build_linear_chain(rules: &[CaseRule], fallback_body: usize) -> DecisionNode {
    let mut node = DecisionNode::Leaf(fallback_body);
    for &rule in rules.iter().rev() {
        node = DecisionNode::Branch {
            mask: rule.care_mask,
            value: rule.value,
            then_node: Box::new(DecisionNode::Leaf(rule.body_idx)),
            else_node: Box::new(node),
        };
    }
    node
}

fn best_switch_slice(
    rules: &[CaseRule],
    common_care: u64,
    sel_width: usize,
) -> Option<(usize, usize)> {
    let max_width = sel_width.min(8);
    let mut best: Option<(
        (usize, std::cmp::Reverse<usize>, usize, usize),
        (usize, usize),
    )> = None;
    let mut counts = [0usize; 256];

    for width in 2..=max_width {
        let min_buckets = min_switch_buckets(width);
        let slice_low_mask = mask_for_width(width);
        let domain = 1usize << width;
        for lsb in 0..=(sel_width - width) {
            let slice_mask = slice_low_mask << lsb;
            if (common_care & slice_mask) != slice_mask {
                continue;
            }
            counts[..domain].fill(0);
            let mut distinct = 0usize;
            let mut max_bucket = 0usize;
            for rule in rules {
                let key = ((rule.value >> lsb) & slice_low_mask) as usize;
                let c = &mut counts[key];
                if *c == 0 {
                    distinct += 1;
                }
                *c += 1;
                if *c > max_bucket {
                    max_bucket = *c;
                }
            }
            if distinct < min_buckets && distinct != domain {
                continue;
            }
            // Prefer smaller worst-case bucket, then more distinct buckets,
            // then narrower table width, then lower LSB offset.
            let score = (max_bucket, std::cmp::Reverse(distinct), width, lsb);
            if best.is_none_or(|(best_score, _)| score < best_score) {
                best = Some((score, (lsb, width)));
            }
        }
    }

    best.map(|(_, slice)| slice)
}

fn collect_reachable_bodies(node: &DecisionNode, reachable: &mut [bool]) {
    match node {
        DecisionNode::Leaf(body_idx) => {
            if *body_idx != TAIL_BODY {
                reachable[*body_idx] = true;
            }
        }
        DecisionNode::Branch {
            then_node,
            else_node,
            ..
        } => {
            collect_reachable_bodies(then_node, reachable);
            collect_reachable_bodies(else_node, reachable);
        }
        DecisionNode::Switch {
            width,
            cases,
            default,
            ..
        } => {
            for (_, child) in cases {
                collect_reachable_bodies(child, reachable);
            }
            if cases.len() < (1usize << *width) {
                collect_reachable_bodies(default, reachable);
            }
        }
        DecisionNode::Sequence { stages, fallback } => {
            for stage in stages {
                collect_reachable_bodies(stage, reachable);
                if !contains_body(stage, TAIL_BODY) {
                    return;
                }
            }
            collect_reachable_bodies(fallback, reachable);
        }
    }
}

fn contains_body(node: &DecisionNode, target: usize) -> bool {
    match node {
        DecisionNode::Leaf(body_idx) => *body_idx == target,
        DecisionNode::Branch {
            then_node,
            else_node,
            ..
        } => contains_body(then_node, target) || contains_body(else_node, target),
        DecisionNode::Switch {
            width,
            cases,
            default,
            ..
        } => {
            cases.iter().any(|(_, child)| contains_body(child, target))
                || (cases.len() < (1usize << *width) && contains_body(default, target))
        }
        DecisionNode::Sequence { stages, fallback } => {
            for stage in stages {
                if target != TAIL_BODY && contains_body(stage, target) {
                    return true;
                }
                if !contains_body(stage, TAIL_BODY) {
                    return false;
                }
            }
            contains_body(fallback, target)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval_decision_tree(node: &DecisionNode, x: u64, tail: Option<&DecisionNode>) -> usize {
        match node {
            DecisionNode::Leaf(body) => {
                if *body == TAIL_BODY {
                    eval_decision_tree(tail.expect("tail node"), x, None)
                } else {
                    *body
                }
            }
            DecisionNode::Branch {
                mask,
                value,
                then_node,
                else_node,
            } => {
                if (x & mask) == *value {
                    eval_decision_tree(then_node, x, tail)
                } else {
                    eval_decision_tree(else_node, x, tail)
                }
            }
            DecisionNode::Switch {
                lsb,
                width,
                cases,
                default,
            } => {
                let key = ((x >> lsb) & mask_for_width(*width)) as u8;
                if let Some((_, child)) = cases.iter().find(|(k, _)| *k == key) {
                    eval_decision_tree(child, x, tail)
                } else {
                    eval_decision_tree(default, x, tail)
                }
            }
            DecisionNode::Sequence { stages, fallback } => {
                for stage in stages {
                    let res = eval_stage_for_tail(stage, x);
                    if res != TAIL_BODY {
                        return res;
                    }
                }
                eval_decision_tree(fallback, x, tail)
            }
        }
    }

    fn eval_stage_for_tail(node: &DecisionNode, x: u64) -> usize {
        match node {
            DecisionNode::Leaf(body) => *body,
            DecisionNode::Branch {
                mask,
                value,
                then_node,
                else_node,
            } => {
                if (x & mask) == *value {
                    eval_stage_for_tail(then_node, x)
                } else {
                    eval_stage_for_tail(else_node, x)
                }
            }
            DecisionNode::Switch {
                lsb,
                width,
                cases,
                default,
            } => {
                let key = ((x >> lsb) & mask_for_width(*width)) as u8;
                if let Some((_, child)) = cases.iter().find(|(k, _)| *k == key) {
                    eval_stage_for_tail(child, x)
                } else {
                    eval_stage_for_tail(default, x)
                }
            }
            DecisionNode::Sequence { stages, fallback } => {
                for stage in stages {
                    let res = eval_stage_for_tail(stage, x);
                    if res != TAIL_BODY {
                        return res;
                    }
                }
                eval_stage_for_tail(fallback, x)
            }
        }
    }

    fn eval_reference(rules: &[CaseRule], fallback: usize, x: u64) -> usize {
        for rule in rules {
            if (x & rule.care_mask) == (rule.value & rule.care_mask) {
                return rule.body_idx;
            }
        }
        fallback
    }

    #[test]
    fn decision_tree_matches_reference_priority_exhaustively() {
        // 8-bit space: overlapping wildcards, default-body shadowing earlier
        // than a wildcard match, duplicate patterns, and a disjoint tail rule
        // forcing a Prefix split.
        let rules = vec![
            // Prefix: all care about bits [3:0]
            CaseRule {
                care_mask: 0b0010_1111,
                value: 0b0010_0001,
                body_idx: 0, // illegal shadow before wildcard!
            },
            CaseRule {
                care_mask: 0b0000_1111,
                value: 0b0000_0001,
                body_idx: 1,
            },
            CaseRule {
                care_mask: 0b1100_1111,
                value: 0b1000_0010,
                body_idx: 2,
            },
            CaseRule {
                care_mask: 0b1100_1111,
                value: 0b0100_0010,
                body_idx: 3,
            },
            CaseRule {
                care_mask: 0b0000_1111,
                value: 0b0000_0011,
                body_idx: 4,
            },
            CaseRule {
                care_mask: 0b0000_1111,
                value: 0b0000_0100,
                body_idx: 5,
            },
            // Tail rule with disjoint care bits [7:6] (breaks common_care)
            CaseRule {
                care_mask: 0b1100_0000,
                value: 0b1100_0000,
                body_idx: 6,
            },
            // Trailing default-equivalent rules (must be pruned)
            CaseRule {
                care_mask: 0b0000_1111,
                value: 0b0000_1000,
                body_idx: 0,
            },
        ];

        let tree = plan_node(&rules, 0, 0, 0xff, 8);
        for x in 0..=255u64 {
            assert_eq!(
                eval_decision_tree(&tree, x, None),
                eval_reference(&rules, 0, x),
                "mismatch for selector {x:#04x}"
            );
        }
    }

    #[test]
    fn nested_sequence_contains_body_scopes_tail_correctly() {
        // An inner Sequence whose `fallback` does not reach TAIL_BODY must not
        // make the enclosing Sequence think TAIL_BODY is reachable.
        let inner = DecisionNode::Sequence {
            stages: vec![DecisionNode::Branch {
                mask: 1,
                value: 1,
                then_node: Box::new(DecisionNode::Leaf(1)),
                else_node: Box::new(DecisionNode::Leaf(TAIL_BODY)),
            }],
            fallback: Box::new(DecisionNode::Leaf(2)),
        };
        assert!(!contains_body(&inner, TAIL_BODY));
        assert!(contains_body(&inner, 1));
        assert!(contains_body(&inner, 2));

        let inner_reaches_outer = DecisionNode::Sequence {
            stages: vec![DecisionNode::Branch {
                mask: 1,
                value: 1,
                then_node: Box::new(DecisionNode::Leaf(1)),
                else_node: Box::new(DecisionNode::Leaf(TAIL_BODY)),
            }],
            fallback: Box::new(DecisionNode::Branch {
                mask: 2,
                value: 2,
                then_node: Box::new(DecisionNode::Leaf(2)),
                else_node: Box::new(DecisionNode::Leaf(TAIL_BODY)),
            }),
        };
        assert!(contains_body(&inner_reaches_outer, TAIL_BODY));
    }

    #[test]
    fn disjoint_care_masks_plan_iteratively_without_stack_overflow() {
        // 4,000 rules alternating between disjoint 32-bit care masks with
        // distinct bodies must plan and evaluate in O(1) stack depth.
        let mut rules = Vec::with_capacity(4_000);
        for i in 0..4_000usize {
            let (care_mask, value) = if i % 2 == 0 {
                (0x0000_0000_ffff_ffffu64, (i as u64) + 1)
            } else {
                (0xffff_ffff_0000_0000u64, ((i as u64) + 1) << 32)
            };
            rules.push(CaseRule {
                care_mask,
                value,
                body_idx: i + 1,
            });
        }
        let tree = plan_node(&rules, 0, 0, u64::MAX, 64);
        assert_eq!(eval_decision_tree(&tree, 1, None), 1);
        assert_eq!(eval_decision_tree(&tree, 2u64 << 32, None), 2);
        assert_eq!(eval_decision_tree(&tree, 3999, None), 3999);
        assert_eq!(eval_decision_tree(&tree, 4000u64 << 32, None), 4000);
        assert_eq!(eval_decision_tree(&tree, 0, None), 0);
    }
}
