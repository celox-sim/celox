#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
use std::sync::Arc;

#[cfg(feature = "host-runtime")]
use crate::ir::LaidOutProgram;
use crate::ir::{AbsoluteAddr, OptimizedSir};
#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
use crate::ir::{
    ExecutionUnit, RegionedAbsoluteAddr, SPARSE_WORKING_REGION, STABLE_REGION, WORKING_REGION,
};

#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
pub use celox_sir_opt::optimizer::pass_eliminate_working_round_trip;
#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
pub(crate) use celox_sir_opt::optimizer::promote_eval_apply_working_round_trips;
pub(crate) use celox_sir_opt::optimizer::{
    eliminate_shared_comb_state_stores, promote_fused_comb_static_slots,
    remove_dead_sir_definitions,
};

pub(crate) fn retain_final_identity_aliases(program: &mut OptimizedSir, four_state: bool) {
    super::with_optimized_program(program, |unit| {
        celox_sir_opt::optimizer::retain_final_identity_aliases(unit, four_state);
    });
}

pub(crate) fn redirect_final_alias_accesses(
    program: &mut OptimizedSir,
    aliases: &crate::HashMap<AbsoluteAddr, AbsoluteAddr>,
) {
    super::with_optimized_program(program, |unit| {
        celox_sir_opt::optimizer::redirect_final_alias_accesses(unit, aliases);
    });
}

pub(crate) fn remove_final_identity_alias_stores(
    program: &mut OptimizedSir,
    validated_aliases: &crate::HashMap<AbsoluteAddr, AbsoluteAddr>,
    four_state: bool,
) {
    super::with_optimized_program(program, |unit| {
        celox_sir_opt::optimizer::remove_final_identity_alias_stores(
            unit,
            validated_aliases,
            four_state,
        );
    });
}

#[cfg(feature = "host-runtime")]
pub(crate) fn optimize_rooted_comb_memory(
    program: &mut LaidOutProgram,
    externally_live: &crate::HashSet<AbsoluteAddr>,
    four_state: bool,
) {
    let shared_storage = program.shared_storage();
    super::with_laid_out_program(program, |unit| {
        celox_sir_opt::optimizer::optimize_rooted_comb_memory(
            unit,
            externally_live,
            &shared_storage,
            four_state,
        );
    });
}

#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
pub(crate) fn optimize_native_merged_chain(
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    layout: &crate::backend::MemoryLayout,
    four_state: bool,
    recover_merged_effect_regions: bool,
    diagnostics: &crate::optimizer::SirDiagnostics,
    is_cancelled: impl Fn() -> bool,
) -> Result<(), celox_sir_opt::OptimizationError> {
    let element_widths = Arc::new(
        layout
            .unpacked_arrays
            .iter()
            .filter(|(_, array)| {
                // Element boundaries are a storage contract, including for
                // large arrays and wide elements. Omitting them lets merged
                // block optimization coalesce writes across padding gaps.
                array.element_width != 0 && array.element_stride * 8 != array.element_width
            })
            .flat_map(|(&address, array)| {
                [STABLE_REGION, WORKING_REGION, SPARSE_WORKING_REGION].map(move |region| {
                    (
                        RegionedAbsoluteAddr::from_absolute_addr(region, address),
                        array.element_width,
                    )
                })
            })
            .collect(),
    );
    let known_two_state_objects = (four_state && layout.four_state).then(|| {
        Arc::new(
            layout
                .offsets
                .keys()
                .copied()
                .filter(|addr| !layout.is_4states.get(addr).copied().unwrap_or(false))
                .collect::<crate::HashSet<_>>(),
        )
    });
    celox_sir_opt::optimizer::optimize_merged_chain_with_known_two_state(
        eu,
        element_widths,
        |destination, start, width| {
            if four_state
                && layout.four_state
                && layout
                    .is_4states
                    .get(&destination.absolute_addr())
                    .copied()
                    .unwrap_or(false)
            {
                return false;
            }
            packed_range_is_physically_contiguous(layout, destination, start, width)
        },
        four_state,
        known_two_state_objects,
        recover_merged_effect_regions,
        diagnostics,
        is_cancelled,
    )
}

#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
pub(crate) fn optimize_speculative_two_state_sir(
    eu: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    layout: &crate::backend::MemoryLayout,
    four_state: bool,
    run_branchify: bool,
    diagnostics: &crate::optimizer::SirDiagnostics,
    is_cancelled: impl Fn() -> bool,
) -> Result<(), celox_sir_opt::OptimizationError> {
    let unpacked_element_widths = Arc::new(
        layout
            .unpacked_arrays
            .iter()
            .filter(|(_, array)| array.element_width != 0)
            .map(|(&address, array)| (address, array.element_width))
            .collect(),
    );
    let known_two_state_objects = (four_state && layout.four_state).then(|| {
        Arc::new(
            layout
                .offsets
                .keys()
                .copied()
                .filter(|addr| !layout.is_4states.get(addr).copied().unwrap_or(false))
                .collect::<crate::HashSet<_>>(),
        )
    });
    celox_sir_opt::optimizer::optimize_speculative_two_state_unit(
        eu,
        unpacked_element_widths,
        four_state,
        known_two_state_objects,
        run_branchify,
        diagnostics,
        is_cancelled,
    )
}

#[cfg(all(
    feature = "host-runtime",
    any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    )
))]
fn packed_range_is_physically_contiguous(
    layout: &crate::backend::MemoryLayout,
    destination: RegionedAbsoluteAddr,
    start: usize,
    width: usize,
) -> bool {
    let Some((base_byte, base_bit)) = layout.regioned_static_byte_and_intra(&destination, start)
    else {
        return false;
    };
    (0..width).all(|bit| {
        let Some(bit_offset) = start.checked_add(bit) else {
            return false;
        };
        let Some((byte, intra)) = layout.regioned_static_byte_and_intra(&destination, bit_offset)
        else {
            return false;
        };
        let physical_bit = base_bit + bit;
        byte == base_byte + i32::try_from(physical_bit / 8).unwrap_or(i32::MAX)
            && intra == physical_bit % 8
    })
}
