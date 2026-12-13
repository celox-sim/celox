//! The hidden objects a compiled scheduler exchanges with the runtime.

use super::*;

/// Declare the hidden objects a compiled scheduler exchanges with the
/// runtime (`RuntimeSchema::scheduler`) as variables of the top module, for
/// a design with `process_count` process kernels and about
/// `expected_events` events, whose edge and level masks hold one bit per
/// event in whole 64-bit words. A design without kernels has them too: host
/// clocks may run in a compiled scheduler.
pub(super) fn declare_scheduler_slots(
    modules: &mut HashMap<ModuleId, SimModule>,
    root: ModuleId,
    process_count: usize,
    expected_events: usize,
    nba_sites: usize,
) -> Option<celox_design::SchedulerSlots<SourceVarId>> {
    let can_delay_inactive = modules.values().any(|module| {
        module
            .processes
            .iter()
            .any(|process| !process.slots.const_delays)
    });
    let variables = &mut modules.get_mut(&root)?.variables;
    let mut next = variables.keys().map(|id| id.0 + 1).max().unwrap_or(0);
    let mut declare = |name: String, width: usize| {
        let id = SourceVarId(next);
        next += 1;
        variables.insert(
            id,
            crate::symbolic::artifact::SymbolicVariable {
                path: vec!["$scheduler".to_string(), name],
                kind: crate::VariableKind::Variable,
                signed: false,
                metadata: VariableMetadata {
                    width,
                    is_4state: false,
                    kind: DomainKind::Other,
                    type_kind: celox_design::PortTypeKind::Bit,
                    array_dims: Vec::new(),
                    value_kind: Default::default(),
                },
                packed_ranges: Vec::new(),
                packed_dims: vec![width],
                unpacked_ranges: Vec::new(),
                source: None,
                module_affiliated: false,
            },
        );
        id
    };
    Some(celox_design::SchedulerSlots::declare(
        process_count,
        expected_events,
        nba_sites,
        can_delay_inactive,
        &mut declare,
    ))
}
