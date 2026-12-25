//! Backend-independent SIR optimizer.

use crate::ir::*;
use crate::{OptimizationContext, PassOptions, SirPass};

mod api;
#[cfg(test)]
mod call_tests;
mod native;
mod passes;
mod pipeline;

pub(crate) use passes::analysis::state_ssa::StateSsaError;
use passes::*;
use pipeline::pass_manager::ExecutionUnitPass;

pub use crate::{OptimizationError, OptimizationErrorKind};
pub use api::{
    eliminate_shared_comb_state_stores, optimize_rooted_comb_memory,
    promote_eval_apply_working_round_trips, promote_fused_comb_static_slots,
    redirect_final_alias_accesses, remove_dead_sir_definitions, remove_final_identity_alias_stores,
    retain_final_identity_aliases,
};
pub use native::{
    optimize_merged_chain, optimize_merged_chain_with_known_two_state,
    optimize_speculative_two_state_unit,
};
pub use passes::analysis::sir_analysis::known_two_state_registers_with_objects;
pub use passes::{commit_ops, cost_model, pass_eliminate_working_round_trip};

pub(crate) use pipeline::run;
