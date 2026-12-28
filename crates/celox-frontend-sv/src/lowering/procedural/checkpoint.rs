//! Checkpoints of the lowering state: a lowering that fails is rolled back
//! so that the module lowers as if it had never been tried.

use super::*;

/// What [`ProcModule::rollback`] restores.
pub(in crate::lowering) struct Checkpoint {
    pub(super) next_id: SourceVarId,
    pub(super) created: usize,
    pub(super) initial_strings: usize,
    pub(super) temp_counter: usize,
    pub(super) capture_counter: u64,
    pub(super) runtime_event_sites: usize,
    pub(super) function_host_request_sites: usize,
    pub(super) function_wait_sites: usize,
    pub(super) event_assignments: usize,
    pub(super) activation_bindings: usize,
    pub(super) box_changes: usize,
    pub(super) function_nba_sites: usize,
    pub(super) runtime_errors: usize,
    pub(super) extern_functions: usize,
    pub(super) extern_calls: usize,
    pub(super) warnings: usize,
    /// The out-of-line functions, which a discarded lowering may have added.
    pub(super) functions: usize,
}

impl Checkpoint {
    /// The number of runtime event sites at the checkpoint.
    pub fn runtime_event_sites(&self) -> usize {
        self.runtime_event_sites
    }
}

impl ProcModule<'_> {
    /// The lowering state, for [`Self::rollback`].
    pub fn checkpoint(&self) -> Checkpoint {
        // Every field, so that a new one cannot be left out: what a
        // lowering grows, which a rollback restores, and what it never
        // changes or only caches.
        let ProcModule {
            // Restored through `next_id`.
            variables: _,
            name_to_id: _,
            // Follows `name_to_id` (see `bind_name`).
            storage: _,
            next_id,
            constants: _,
            parameter_types: _,
            subroutines: _,
            armed_inputs: _,
            written_names: _,
            instance_aliases: _,
            constant_functions: _,
            dpi_imports: _,
            externs:
                Externs {
                    functions: extern_functions,
                    calls: extern_calls,
                },
            four_state: _,
            no_covergroups: _,
            no_element_references: _,
            program: _,
            forceable: _,
            procedurally_forced: _,
            force_holds: _,
            created,
            initial_strings,
            string_literals: _,
            temp_counter,
            capture_counter,
            runtime:
                RuntimeReports {
                    event_sites: runtime_event_sites,
                    errors: runtime_errors,
                    // Invalidated along with the error codes it indexes.
                    guard_codes: _,
                },
            // Set around the lowering of one statement.
            site_home: _,
            function_sites:
                FunctionSites {
                    host_request: function_host_request_sites,
                    wait: function_wait_sites,
                    nba: function_nba_sites,
                    // Restored with `runtime_event_sites`.
                    flush: _,
                },
            box_changes,
            event_assignments,
            // Filled before any lowering.
            clocking_inputs: _,
            fixed_memories: _,
            queue_events: _,
            class_handles: _,
            // The declaration layouts are permanent. Temporary copies
            // are removed along with their variables in discard_variable.
            dpi_sequence_layouts: _,
            dpi_properties: _,
            warnings,
            calls,
            // Facts of subroutines, the same whatever was lowered.
            suspending_subroutines: _,
            activation_bindings,
        } = self;
        Checkpoint {
            next_id: *next_id,
            created: created.len(),
            initial_strings: initial_strings.len(),
            temp_counter: *temp_counter,
            capture_counter: *capture_counter,
            runtime_event_sites: runtime_event_sites.len(),
            function_host_request_sites: function_host_request_sites.len(),
            function_wait_sites: function_wait_sites.len(),
            function_nba_sites: function_nba_sites.len(),
            event_assignments: event_assignments.len(),
            activation_bindings: activation_bindings.len(),
            box_changes: box_changes.len(),
            runtime_errors: runtime_errors.len(),
            extern_functions: extern_functions.len(),
            extern_calls: *extern_calls,
            warnings: warnings.len(),
            functions: calls
                .as_deref()
                .and_then(|calls| calls.out_of_line.as_ref())
                .map_or(0, super::super::out_of_line::OutOfLine::len),
        }
    }

    /// Forget everything lowered since `checkpoint`, so that the module
    /// lowers as if it had never been.
    pub fn rollback(&mut self, checkpoint: Checkpoint) {
        let Checkpoint {
            next_id,
            created,
            initial_strings,
            temp_counter,
            capture_counter,
            runtime_event_sites,
            function_host_request_sites,
            function_wait_sites,
            function_nba_sites,
            event_assignments,
            activation_bindings,
            box_changes,
            runtime_errors,
            extern_functions,
            extern_calls,
            warnings,
            functions,
        } = checkpoint;
        for id in next_id.0..self.next_id.0 {
            self.discard_variable(SourceVarId(id));
        }
        self.next_id = next_id;
        self.created.truncate(created);
        for record in self.initial_strings.drain(initial_strings..) {
            if let InitialStateData::String(bytes) = record.data {
                self.string_literals.remove(&bytes);
            }
        }
        self.temp_counter = temp_counter;
        self.capture_counter = capture_counter;
        self.runtime.event_sites.truncate(runtime_event_sites);
        self.box_changes.truncate(box_changes);
        // A flush site made since then is gone with it.
        if self
            .function_sites
            .flush
            .is_some_and(|site| site as usize >= runtime_event_sites)
        {
            self.function_sites.flush = None;
        }
        self.function_sites
            .host_request
            .truncate(function_host_request_sites);
        self.function_sites.wait.truncate(function_wait_sites);
        self.event_assignments.truncate(event_assignments);
        self.activation_bindings.truncate(activation_bindings);
        self.function_sites.nba.truncate(function_nba_sites);
        // Codes are numbered from one in registration order.
        self.runtime
            .errors
            .retain(|&code, _| code <= runtime_errors as i64);
        self.runtime
            .guard_codes
            .retain(|_, code| *code <= runtime_errors as i64);
        self.externs.functions.truncate(extern_functions);
        self.externs.calls = extern_calls;
        self.warnings.truncate(warnings);
        if let Some(out_of_line) = self.out_of_line() {
            out_of_line.truncate(functions);
        }
    }
}
