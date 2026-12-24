//! Source-independent symbolic logic tree primitives.
//!
//! This crate owns semantic bit-range state independently of any HDL
//! frontend. Frontends provide their own address identity and SLT node type.

use std::collections::BTreeSet;

use celox_design::VarAtomBase;
use fxhash::{FxHashMap as HashMap, FxHashSet as HashSet};

pub mod canon;
mod condition_groups;
pub mod const_inline;
pub mod decode;
mod lower;
pub mod net_inline;
pub mod next_state;
mod node;
mod node_facts;
mod node_rules;
mod path;
pub mod range_store;
pub mod scheduler;
mod symbolic_store;
mod symbolic_verify;

#[doc(hidden)]
pub use lower::matches_slt_or_scan_group;
pub use lower::{SLTToSIRLowerer, matches_slt_count_idiom};
pub use node::{
    NodeId, SLTForEffect, SLTForFoldGroupState, SLTForFoldResult, SLTForUpdate, SLTIndex,
    SLTIndexKind, SLTLoopBound, SLTNode, SLTNodeArena, SLTNodeArenaEditError, SLTStepOp,
};
pub use node_facts::{SLTNodeFacts, SLTNodeFactsError};
pub use path::{CombStartup, LogicPath, LogicPathId, LogicPathTarget};
pub use range_store::{RangeStore, RangeStoreError};
pub use scheduler::FfAccessSummary;
pub use symbolic_store::SymbolicStore;
pub use symbolic_verify::verify_symbolic_roots;

/// Return the construction-time width cached when a node was interned.
pub fn get_width<A: std::hash::Hash + Eq + Clone>(node: NodeId, arena: &SLTNodeArena<A>) -> usize {
    arena
        .width(node)
        .unwrap_or_else(|| panic!("SLT node id n{} is outside the arena", node.0))
}

/// Whether `node` is statically guaranteed to produce an all-zero four-state
/// X/Z mask on every execution (e.g. `ToTwoState` from procedural `if`,
/// `EqCase`/`NeCase` from `case`, known constants, and pure combinations).
pub fn is_known_two_state_node<A: std::hash::Hash + Eq + Clone>(
    root: NodeId,
    arena: &SLTNodeArena<A>,
) -> bool {
    use celox_design::{BinaryOp, UnaryOp};
    use num_traits::Zero;

    fn visit<A: std::hash::Hash + Eq + Clone>(
        node: NodeId,
        arena: &SLTNodeArena<A>,
        memo: &mut HashMap<NodeId, bool>,
    ) -> bool {
        if let Some(&known) = memo.get(&node) {
            return known;
        }
        // Guard against any unexpected cycle; SLT arenas are DAGs.
        memo.insert(node, false);
        let known = match arena.get(node) {
            SLTNode::Constant(_, mask, _, _) => mask.is_zero(),
            SLTNode::Unary(UnaryOp::ToTwoState, _) => true,
            SLTNode::Binary(_, BinaryOp::EqCase | BinaryOp::NeCase, _) => true,
            SLTNode::Unary(op, inner)
                if !matches!(
                    op,
                    UnaryOp::FromPlanes | UnaryOp::ToPlanes | UnaryOp::Float { .. }
                ) =>
            {
                visit(*inner, arena, memo)
            }
            SLTNode::Binary(lhs, BinaryOp::EqWildcard | BinaryOp::NeWildcard, _) => {
                visit(*lhs, arena, memo)
            }
            SLTNode::Binary(
                lhs,
                BinaryOp::DivU | BinaryOp::DivS | BinaryOp::RemU | BinaryOp::RemS,
                rhs,
            ) => {
                let nonzero_const = matches!(
                    arena.get(*rhs),
                    SLTNode::Constant(val, mask, _, _) if mask.is_zero() && !val.is_zero()
                );
                nonzero_const && visit(*lhs, arena, memo)
            }
            SLTNode::Binary(_, BinaryOp::Float { .. }, _) => false,
            SLTNode::Binary(lhs, _, rhs) => visit(*lhs, arena, memo) && visit(*rhs, arena, memo),
            SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } => {
                visit(*cond, arena, memo)
                    && visit(*then_expr, arena, memo)
                    && visit(*else_expr, arena, memo)
            }
            SLTNode::Slice { expr, .. } => visit(*expr, arena, memo),
            SLTNode::Concat(parts) => parts.iter().all(|(part, _)| visit(*part, arena, memo)),
            SLTNode::Input { .. }
            | SLTNode::Capture { .. }
            | SLTNode::Unary(..)
            | SLTNode::ForFold { .. }
            | SLTNode::ForFoldGroup { .. } => false,
        };
        memo.insert(node, known);
        known
    }

    let mut memo = HashMap::default();
    visit(root, arena, &mut memo)
}

/// Symbolic state keyed by a frontend-independent semantic address.
///
/// `N` is the symbolic expression identity. It remains generic until the SLT
/// arena itself moves into this crate.
/// Bit boundaries discovered while constructing symbolic state.
pub type BoundaryMap<A> = HashMap<A, BTreeSet<usize>>;

/// Source-independent combinational observation recipe retained until SIR construction.
#[derive(Clone, Debug)]
pub struct CombObserver<A> {
    pub site_id: u32,
    pub activation_group: u32,
    pub guard: Option<NodeId>,
    pub args: Vec<NodeId>,
    pub loop_runner: Option<NodeId>,
    pub sensitivity: Vec<VarAtomBase<A>>,
    /// Occurrence counters of sensitivity atoms, each paired with its atom.
    /// Writers count every change, so a value that changes and changes back
    /// between two activation checks still activates the observer.
    pub sensitivity_counters: Vec<(VarAtomBase<A>, A)>,
    pub local_inputs: Vec<(A, NodeId)>,
    pub observed_inputs: Vec<VarAtomBase<A>>,
    pub position_inputs: Vec<VarAtomBase<A>>,
    pub preceding_writes: Vec<VarAtomBase<A>>,
    pub written_before: Vec<VarAtomBase<A>>,
    pub written_input_atoms: Vec<VarAtomBase<A>>,
    pub written_inputs: Vec<A>,
    pub captured_in_loop: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbolic_store_key_is_a_semantic_address_not_a_frontend_id() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        struct DesignAddress(u32);

        let mut store = SymbolicStore::<DesignAddress, u32>::default();
        store.insert(DesignAddress(7), RangeStore::new(None, 8));

        assert!(store.contains_key(&DesignAddress(7)));
    }
}
