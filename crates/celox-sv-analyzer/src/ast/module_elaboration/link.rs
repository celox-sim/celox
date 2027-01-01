//! The module of a package's state, linked with what the scopes of the
//! design hand over (design A's link step).
//!
//! A package analyzed before the full analyses of the specializations sees
//! the specializations of the class templates of other packages as their
//! declarations alone (see `Packages::analyze_packages`). Its bodies are as
//! a later analysis with the full specializations would lower them; what
//! that analysis adds comes from the classes and subroutines the full
//! specializations carry, of every scope that asked for one:
//! - the arms of the dispatchers, `$cast` helpers and randomizations for
//!   the classes the package then sees (IEEE 1800-2023 8.16, 8.20, 18.6.2);
//! - the subroutines its code reaches through them, with their locals, and
//!   the variables, DPI imports and state those name.
//!
//! [`Module::link_package`] adds them to the module of the package's
//! analysis instead of analyzing the package again.

use super::design_dispatch::{Classes, Helper, helper};
use super::finish::{expression_names, process_names, subroutine_locals, subroutine_names};
use super::reachable_imports::{
    const_calls, expr_calls, lvalue_calls, stmt_calls, subroutine_calls,
};
use super::*;
use crate::procedural::{CaseItemBase, CaseLabel};

/// What a link of a package's module does not do, for which the package
/// is analyzed again instead.
#[derive(Debug)]
pub(in crate::ast) struct Unlinkable(pub(in crate::ast) &'static str);

/// What [`Module::keep_reached_state`] dropped of a package's state.
pub(in crate::ast) struct Pruned {
    pub subroutines: Vec<String>,
    pub locals: Vec<String>,
}

impl Module {
    /// Link the module of a package's state, which the analysis of the
    /// packages made, with `view`: the symbols a later analysis of the
    /// package would import (see [`Module::with_specializations`]). The
    /// classes of the package are `own_classes`.
    pub(in crate::ast) fn link_package(
        &mut self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        own_classes: &[Arc<classes::Class>],
        inline_randomizations: &[classes::constraints::InlineRequest],
        view: &scope::ScopeSymbols,
    ) -> Result<(), Unlinkable> {
        // A later specialization can import a qualified copy of a package
        // constant. Unlike state aliases, these signals require the original
        // initializer in declaration order, before the scope's processes.
        // Let the full analysis construct that order and resolve its calls.
        if !view.signals.is_empty() {
            let declared: HashSet<_> = self.signals.iter().map(Signal::name).collect();
            if view.signals.iter().any(|s| !declared.contains(s.name())) {
                return Err(Unlinkable("additional imported constants"));
            }
        }
        let (own_locals, own_subroutines) = self.imported_from;
        self.locals.truncate(own_locals);
        self.subroutines.truncate(own_subroutines);
        link_own(
            &mut self.subroutines,
            tree,
            session,
            own_classes,
            inline_randomizations,
            view,
        )?;
        self.imported_from.1 = self.subroutines.len();
        self.link_imported(view)?;
        self.link_state_signals(session, view);
        for import in &view.dpi_imports {
            if !self
                .dpi_imports
                .iter()
                .any(|known| known.name() == import.name())
            {
                self.dpi_imports.push(import.clone());
            }
        }
        Ok(())
    }

    /// Add to the module of a package's state what `specialized`, the module
    /// of specializations of its class templates (see
    /// `Module::of_specializations`), adds: the methods and locals of the
    /// specializations as the module's own, their statics as variables, and
    /// the initializers of those after the module's own static initializers.
    /// A subroutine both have, such as the inline randomization of a class
    /// of the package that `specialized` made again over the classes the
    /// specializations add, is `specialized`'s. What either imports is
    /// linked again (see [`Self::link_package`]).
    pub(in crate::ast) fn merge_specializations(&mut self, specialized: &Module) {
        let (own_locals, own_subroutines) = self.imported_from;
        let made: HashMap<&str, &Arc<Subroutine>> = specialized.subroutines
            [..specialized.imported_from.1]
            .iter()
            .map(|subroutine| (subroutine.name.as_str(), subroutine))
            .collect();
        for subroutine in &mut self.subroutines[..own_subroutines] {
            if let Some(made) = made.get(subroutine.name.as_str()) {
                *subroutine = Arc::clone(made);
            }
        }
        let known: HashSet<String> = self
            .subroutines
            .iter()
            .map(|subroutine| subroutine.name.clone())
            .collect();
        let added: Vec<Arc<Subroutine>> = specialized.subroutines[..specialized.imported_from.1]
            .iter()
            .filter(|subroutine| !known.contains(&subroutine.name))
            .cloned()
            .collect();
        let added_subroutines = added.len();
        self.subroutines
            .splice(own_subroutines..own_subroutines, added);
        let known: HashSet<String> = self.locals.iter().map(|local| local.name.clone()).collect();
        let added: Vec<Arc<LocalVariable>> = specialized.locals[..specialized.imported_from.0]
            .iter()
            .filter(|local| !known.contains(&local.name))
            .cloned()
            .collect();
        let added_locals = added.len();
        self.locals.splice(own_locals..own_locals, added);
        self.imported_from = (
            own_locals + added_locals,
            own_subroutines + added_subroutines,
        );
        let known: HashSet<String> = self
            .signals
            .iter()
            .map(|signal| signal.name.clone())
            .collect();
        // The statics of the specializations are the package's own
        // variables. Those of other packages it names are linked from those
        // packages (see `link_state_signals`).
        let own = self.name.clone();
        self.signals.extend(
            specialized
                .signals
                .iter()
                .filter(|signal| !known.contains(&signal.name))
                .filter(|signal| {
                    signal
                        .package_variable
                        .as_ref()
                        .is_none_or(|(package, _)| *package == own)
                })
                .map(|signal| {
                    let mut signal = signal.clone();
                    signal.package_variable = None;
                    signal
                }),
        );
        for import in &specialized.dpi_imports {
            if !self
                .dpi_imports
                .iter()
                .any(|known| known.name() == import.name())
            {
                self.dpi_imports.push(import.clone());
            }
        }
        // The initializers of the specializations' statics run after the
        // package's own initializers, in their order, and before its other
        // processes (IEEE 1800-2023 10.5).
        let first_block = self
            .initial_processes
            .iter()
            .position(|process| !process.is_initializer())
            .unwrap_or(self.initial_processes.len());
        self.initial_processes.splice(
            first_block..first_block,
            specialized
                .initial_processes
                .iter()
                .filter(|process| process.is_initializer())
                .cloned(),
        );
        self.ff_processes
            .extend(specialized.ff_processes.iter().cloned());
    }

    /// Keep of the module of a package's state only what the specializations
    /// `classes` of its class templates give it: their methods, with the
    /// locals they declare, their statics `statics` and the static locals of
    /// the methods as variables, and the statements of its initializers
    /// that initialize those (see `packages::with_full_analysis`).
    pub(in crate::ast) fn keep_only_classes(
        &mut self,
        classes: &HashSet<String>,
        statics: &HashSet<String>,
    ) {
        let of_class = |name: &str| {
            classes.iter().any(|class| {
                name.strip_prefix(class.as_str())
                    .is_some_and(|rest| rest.starts_with("::"))
            })
        };
        let kept: Vec<Arc<Subroutine>> = self.subroutines[..self.imported_from.1]
            .iter()
            .filter(|subroutine| of_class(&subroutine.name))
            .cloned()
            .collect();
        let declared: HashSet<String> = kept
            .iter()
            .flat_map(|subroutine| subroutine_locals(subroutine))
            .collect();
        let locals: Vec<Arc<LocalVariable>> = self.locals[..self.imported_from.0]
            .iter()
            .filter(|local| declared.contains(&local.name))
            .cloned()
            .collect();
        let persistent: HashSet<String> = kept
            .iter()
            .flat_map(|subroutine| subroutine.persistent_locals.iter().cloned())
            .collect();
        self.signals
            .retain(|signal| statics.contains(&signal.name) || persistent.contains(&signal.name));
        // The initializers of the statics, and of the static locals of the
        // methods (IEEE 1800-2023 6.21, 10.5).
        let initializes = |stmt: &Stmt| match stmt {
            Stmt::Assign {
                lhs: LValue::Ident(name) | LValue::Select { name, .. },
                ..
            } => statics.contains(name) || persistent.contains(name),
            _ => false,
        };
        for process in &mut self.initial_processes {
            process.body.retain(&initializes);
        }
        self.initial_processes
            .retain(|process| process.is_initializer() && !process.body.is_empty());
        self.ff_processes.clear();
        self.comb_processes.clear();
        self.assignments.clear();
        self.imported_from = (locals.len(), kept.len());
        self.subroutines = kept;
        self.locals = locals;
    }

    /// Keep of the subroutines of a package's state only those its processes
    /// and initializers reach, through any chain of calls, and of the locals
    /// only those the kept subroutines declare or name and those its
    /// processes and assignments name. A package has no hierarchical
    /// references (IEEE 1800-2023 26.2), so no other code names a
    /// subroutine's locals. Nothing but the lowering of the state reads its
    /// subroutines: the modules that call a package's subroutines carry
    /// copies of their own, and a state module's call may only name a unit
    /// of the root (see `out_of_line::home` in the frontend). Returns the
    /// names of the subroutines and locals dropped (see
    /// `crate::ir::Module::pruned` and `crate::ir::Module::pruned_local`).
    pub(in crate::ast) fn keep_reached_state(&mut self) -> Pruned {
        let reached = self.reached_subroutines(Vec::new());
        let own_subroutines = self.subroutines[..self.imported_from.1]
            .iter()
            .filter(|subroutine| reached.contains(&subroutine.name))
            .count();
        let (kept, dropped): (Vec<_>, Vec<_>) = std::mem::take(&mut self.subroutines)
            .into_iter()
            .partition(|subroutine| reached.contains(&subroutine.name));
        // The locals the kept subroutines declare or name, and those the
        // processes and assignments name, as the variables of a block of
        // theirs.
        let mut used = self.root_names();
        for subroutine in &kept {
            used.extend(subroutine_locals(subroutine));
            subroutine_names(subroutine, &mut used);
        }
        let own_locals = self.locals[..self.imported_from.0]
            .iter()
            .filter(|local| used.contains(&local.name))
            .count();
        let (locals, unused): (Vec<_>, Vec<_>) = std::mem::take(&mut self.locals)
            .into_iter()
            .partition(|local| used.contains(&local.name));
        self.locals = locals;
        self.subroutines = kept;
        self.imported_from = (own_locals, own_subroutines);
        Pruned {
            subroutines: dropped
                .into_iter()
                .map(|subroutine| subroutine.name.clone())
                .collect(),
            locals: unused.into_iter().map(|local| local.name.clone()).collect(),
        }
    }

    /// The subroutines the module's processes and initializers reach, and
    /// subroutines `roots`, through any chain of calls.
    fn reached_subroutines(&mut self, roots: Vec<String>) -> HashSet<String> {
        // The roots: what the module runs, without its subroutines.
        let subroutines = std::mem::take(&mut self.subroutines);
        let mut pending = self
            .own_calls()
            .into_iter()
            .map(str::to_owned)
            .chain(roots)
            .collect::<Vec<_>>();
        self.subroutines = subroutines;
        let by_name: HashMap<&str, &Arc<Subroutine>> = self
            .subroutines
            .iter()
            .map(|subroutine| (subroutine.name.as_str(), subroutine))
            .collect();
        let mut reached: HashSet<String> = HashSet::default();
        while let Some(name) = pending.pop() {
            let Some(subroutine) = by_name.get(name.as_str()) else {
                continue;
            };
            if !reached.insert(name) {
                continue;
            }
            let mut calls = Vec::new();
            subroutine_calls(subroutine, &mut calls);
            pending.extend(
                calls
                    .into_iter()
                    .filter(|call| !reached.contains(*call))
                    .map(str::to_owned),
            );
        }
        reached
    }

    /// What a module that is not a package's state keeps of its code: the
    /// subroutines it reaches, and every local but those only the others
    /// declare and the unused ones of the packages it uses. Returns the names of the subroutines kept and of the locals
    /// dropped, which `crate::ir::Module::keeping` applies once the
    /// module's overrides are exported (their dispatchers may be ones only
    /// the scopes receiving the export call).
    ///
    /// The roots are what the module runs, and the subroutines it declares
    /// outside classes: other modules call those through hierarchical names
    /// (IEEE 1800-2023 23.6) and virtual interfaces (25.9), foreign code
    /// through DPI exports (35.7), and hierarchical names name their locals
    /// and those of the module's blocks, so those locals stay too. A
    /// hierarchical reference to a module variable can end at an object
    /// handle, on which the caller can invoke a method (8.4, 23.6).
    pub(crate) fn reached_code(&mut self) -> (HashSet<String>, HashSet<String>) {
        // With no subroutines or imported locals nothing can be dropped.
        // Avoid collecting every identifier of the module into root_names.
        if self.subroutines.is_empty() && self.imported_from.0 == self.locals.len() {
            return (HashSet::default(), HashSet::default());
        }
        let roots = self.subroutines[..self.imported_from.1]
            .iter()
            .filter(|subroutine| !subroutine.class_member)
            .map(|subroutine| subroutine.name.clone())
            // Include inherited methods whose owner has no handle of its
            // own in the module, and the dispatchers of virtual methods.
            .chain(
                self.module_methods
                    .0
                    .values()
                    .flat_map(|methods| methods.values().cloned()),
            )
            .collect();
        let reached = self.reached_subroutines(roots);
        let mut used = self.root_names();
        for subroutine in self
            .subroutines
            .iter()
            .filter(|subroutine| reached.contains(&subroutine.name))
        {
            used.extend(subroutine_locals(subroutine));
            subroutine_names(subroutine, &mut used);
        }
        // The module's own locals that only dropped subroutines declare, and
        // the unused locals of the packages it uses, which no hierarchical
        // name reaches.
        let mut dropped_locals: HashSet<String> = self
            .subroutines
            .iter()
            .filter(|subroutine| !reached.contains(&subroutine.name))
            .flat_map(|subroutine| subroutine_locals(subroutine))
            .filter(|name| !used.contains(name))
            .collect();
        dropped_locals.extend(
            self.locals[self.imported_from.0..]
                .iter()
                .filter(|local| !used.contains(&local.name))
                .map(|local| local.name.clone()),
        );
        (reached, dropped_locals)
    }

    /// The names the module's processes and assignments read, write or
    /// call, besides its subroutines.
    fn root_names(&self) -> HashSet<String> {
        let mut names = HashSet::default();
        let assignment = |lhs: &LValue, rhs: &Expr, names: &mut HashSet<String>| {
            if let LValue::Ident(name) | LValue::Select { name, .. } = lhs {
                names.insert(name.clone());
            }
            expression_names(rhs, names);
        };
        for process in &self.comb_processes {
            process_names(&process.body, &mut names);
            process_names(&process.sensitivity_body, &mut names);
            for each in &process.assignments {
                assignment(&each.lhs, &each.rhs, &mut names);
            }
        }
        for process in &self.ff_processes {
            process_names(&process.body, &mut names);
        }
        for process in &self.initial_processes {
            process_names(&process.body, &mut names);
            process_names(&process.validation_body, &mut names);
        }
        names
    }

    /// Add the subroutines of other scopes the package's code reaches, with
    /// their locals, and the locals of those it imports (see
    /// `ScopeElaboration::lower_imported`).
    fn link_imported(&mut self, view: &scope::ScopeSymbols) -> Result<(), Unlinkable> {
        let mut known: HashSet<&str> = self
            .subroutines
            .iter()
            .map(|subroutine| subroutine.name.as_str())
            .collect();
        let mut imported: HashMap<&str, &Arc<Subroutine>> = HashMap::default();
        for subroutine in &view.subroutines {
            if !known.contains(subroutine.name.as_str()) {
                imported
                    .entry(subroutine.name.as_str())
                    .or_insert(subroutine);
            }
        }
        let design = view.design_subroutines.0.clone();
        let reachable = self.reachable(&imported, design.as_deref(), &known)?;
        let unreached_locals: HashSet<String> = view
            .subroutines
            .iter()
            .filter(|subroutine| {
                covergroups::is_class(&subroutine.name)
                    && !reachable.contains(subroutine.name.as_str())
                    && !known.contains(subroutine.name.as_str())
            })
            .flat_map(|subroutine| subroutine_locals(subroutine))
            .collect();
        let mut missing = view
            .subroutines
            .iter()
            .filter(|subroutine| {
                reachable.contains(subroutine.name.as_str())
                    && known.insert(subroutine.name.as_str())
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut foreign_locals = Vec::new();
        let mut named_signals = Vec::new();
        if let Some(design) = &design {
            let mut names: Vec<_> = reachable
                .iter()
                .filter(|name| known.insert(name))
                .copied()
                .collect();
            names.sort_unstable();
            let mut named = HashSet::default();
            for name in names {
                missing.push(design.subroutines[name].clone());
            }
            for subroutine in self.subroutines.iter().chain(&missing) {
                // A method handed over by a type argument can name state
                // and DPI functions in a package the template did not import.
                subroutine_names(subroutine, &mut named);
                foreign_locals.extend(subroutine_locals(subroutine));
            }
            foreign_locals.retain(|local| design.locals.contains_key(local));
            let mut named: Vec<String> = named.into_iter().collect();
            named.sort_unstable();
            for name in &named {
                if let Some(signal) = design.state_signals.get(name) {
                    named_signals.push(signal.clone());
                }
                if let Some(import) = design.dpi_imports.get(name)
                    && !self
                        .dpi_imports
                        .iter()
                        .any(|known| known.name() == import.name())
                {
                    self.dpi_imports.push(import.clone());
                }
            }
        }
        self.subroutines.extend(missing);
        for signal in named_signals {
            if !self.signals.iter().any(|known| known.name == signal.name) {
                self.signals.push(signal);
            }
        }
        let mut known: HashSet<String> =
            self.locals.iter().map(|local| local.name.clone()).collect();
        let mut missing = view
            .locals
            .iter()
            .filter(|local| {
                !unreached_locals.contains(&local.name) && known.insert(local.name.clone())
            })
            .cloned()
            .collect::<Vec<_>>();
        if let Some(design) = &design {
            for name in &foreign_locals {
                if known.insert(name.clone()) {
                    missing.push(Arc::clone(&design.locals[name]));
                }
            }
        }
        self.locals.extend(missing);
        Ok(())
    }

    /// The subroutines of `imported` and `design` the module's own code
    /// reaches (see `ScopeElaboration::reachable_imports`).
    fn reachable<'a>(
        &self,
        imported: &HashMap<&'a str, &'a Arc<Subroutine>>,
        design: Option<&'a packages::DesignSubroutines>,
        known: &HashSet<&str>,
    ) -> Result<HashSet<&'a str>, Unlinkable> {
        let mut reached = HashSet::default();
        let mut pending: Vec<&'a Subroutine> = Vec::new();
        let mut dangling = false;
        let mut visit = |name: &str, reached: &mut HashSet<&'a str>, pending: &mut Vec<_>| {
            let found = imported
                .get_key_value(name)
                .map(|(&name, &subroutine)| (name, &**subroutine))
                .or_else(|| {
                    design
                        .filter(|_| !known.contains(name))
                        .and_then(|design| design.subroutines.get_key_value(name))
                        .map(|(name, subroutine)| (name.as_str(), subroutine.as_ref()))
                });
            match found {
                Some((name, subroutine)) => {
                    if reached.insert(name) {
                        pending.push(subroutine);
                    }
                }
                None => {
                    dangling |= !known.contains(name)
                        && (covergroups::is_instance_subroutine(name)
                            || covergroups::is_class(name));
                }
            }
        };
        for name in self.own_calls() {
            visit(name, &mut reached, &mut pending);
        }
        let mut calls = Vec::new();
        while let Some(subroutine) = pending.pop() {
            subroutine_calls(subroutine, &mut calls);
            for name in calls.drain(..) {
                visit(name, &mut reached, &mut pending);
            }
        }
        // A covergroup subroutine the round dropped as unreached, or one an
        // interface's copy cannot call.
        if dangling {
            return Err(Unlinkable("covergroup subroutine"));
        }
        Ok(reached)
    }

    /// The subroutines the module's own processes, subroutines, instances
    /// and declarations call (see `ScopeElaboration::own_calls`).
    fn own_calls(&self) -> Vec<&str> {
        let mut calls = Vec::new();
        for process in &self.comb_processes {
            process
                .condition
                .iter()
                .for_each(|condition| const_calls(condition, &mut calls));
            stmt_calls(&process.body, &mut calls);
            stmt_calls(&process.sensitivity_body, &mut calls);
            for assignment in &process.assignments {
                lvalue_calls(&assignment.lhs, &mut calls);
                expr_calls(&assignment.rhs, &mut calls);
            }
        }
        for process in &self.ff_processes {
            stmt_calls(&process.body, &mut calls);
        }
        for process in &self.initial_processes {
            process
                .condition
                .iter()
                .for_each(|condition| const_calls(condition, &mut calls));
            stmt_calls(&process.body, &mut calls);
            stmt_calls(&process.validation_body, &mut calls);
        }
        for subroutine in &self.subroutines {
            subroutine_calls(subroutine, &mut calls);
        }
        calls.extend(
            self.generated_parameters
                .subroutine_targets()
                .map(String::as_str),
        );
        for instance in &self.instances {
            instance
                .condition()
                .iter()
                .for_each(|condition| const_calls(condition, &mut calls));
            for parameter in instance.parameter_overrides() {
                parameter
                    .value()
                    .iter()
                    .for_each(|value| const_calls(value, &mut calls));
                if let Some(pattern) = parameter.bound_pattern() {
                    pattern.expressions(&mut |expr| expr_calls(expr, &mut calls));
                }
            }
            for connection in instance.port_connections() {
                connection
                    .actual_expr()
                    .iter()
                    .for_each(|expr| expr_calls(expr, &mut calls));
                if let Some(pattern) = connection.bound_pattern() {
                    pattern.expressions(&mut |expr| expr_calls(expr, &mut calls));
                }
            }
        }
        for port in &self.ports {
            port.default
                .iter()
                .for_each(|default| const_calls(default, &mut calls));
        }
        for parameter in &self.parameters {
            parameter
                .value()
                .iter()
                .for_each(|value| const_calls(value, &mut calls));
        }
        calls
    }

    /// As in `ScopeElaboration::ports_and_signals`, keep each imported
    /// state name not already declared. A method of a foreign class can
    /// refer to a local package variable by its qualified name. That name
    /// is a reference back to the existing storage (`Signal::package_variable`).
    fn link_state_signals(&mut self, session: &mut Session, view: &scope::ScopeSymbols) {
        let known: HashSet<String> = self
            .signals
            .iter()
            .map(|signal| signal.name.clone())
            .collect();
        let added: Vec<Signal> = view
            .state_signals
            .iter()
            .filter(|signal| !known.contains(&signal.name))
            .cloned()
            .collect();
        let specialized = virtual_interfaces::specialization_signals(session, added.iter())
            .into_iter()
            .filter(|signal| !known.contains(&signal.name))
            .collect::<Vec<_>>();
        self.signals.extend(added);
        self.signals.extend(specialized);
    }
}

/// Complete the subroutines of a package, `subroutines`, which the analysis
/// of the packages lowered, with what `view` holds: the
/// arms of the dispatchers, `$cast` helpers and randomizations for the
/// classes the package sees with it, and the inline randomizations of the
/// requests it holds. The classes of the package are `own_classes`, and
/// its own requests `inline_randomizations`.
pub(in crate::ast) fn link_own(
    subroutines: &mut Vec<Arc<Subroutine>>,
    tree: &AnalysisContext<'_>,
    session: &Session,
    own_classes: &[Arc<classes::Class>],
    inline_randomizations: &[classes::constraints::InlineRequest],
    view: &scope::ScopeSymbols,
) -> Result<(), Unlinkable> {
    // The copies of the helpers of other scopes' classes the package's
    // analysis completed are made again from those `view` holds, which may
    // need none (see `ScopeElaboration::complete_dispatchers`).
    let own: HashSet<&str> = own_classes
        .iter()
        .map(|class| class.name.as_str())
        .collect();
    subroutines.retain(|subroutine| match helper(&subroutine.name) {
        Some(Helper::Dispatch { owner, .. } | Helper::Cast { owner }) => own.contains(owner),
        None => true,
    });
    let classes = Classes::new(own_classes.iter().map(Arc::as_ref), None, view);
    complete_helpers(subroutines, tree, &classes, view);
    link_inline_randomizations(subroutines, session, inline_randomizations, &classes, view)?;
    complete_randomizations(subroutines, session, &classes)?;
    Ok(())
}

/// Complete the dispatchers and `$cast` helpers of the package's own
/// classes, and take those of the classes it imports, with the classes
/// it sees that they miss (see `ScopeElaboration::complete_dispatchers`).
fn complete_helpers(
    subroutines: &mut Vec<Arc<Subroutine>>,
    tree: &AnalysisContext<'_>,
    classes: &Classes<'_>,
    view: &scope::ScopeSymbols,
) {
    for subroutine in subroutines.iter_mut() {
        if helper(&subroutine.name).is_some()
            && let Some(complete) = classes.complete(&subroutine.name.clone(), subroutine)
        {
            *subroutine = Arc::new(complete);
        }
    }
    let own: HashSet<String> = subroutines
        .iter()
        .map(|subroutine| subroutine.name.clone())
        .collect();
    let mut first_imported: HashMap<&str, &Subroutine> = HashMap::default();
    for subroutine in &view.subroutines {
        first_imported
            .entry(subroutine.name.as_str())
            .or_insert(subroutine);
    }
    let mut taken = HashSet::default();
    for class in view.classes.iter().chain(&view.object_classes) {
        let names = class
            .dispatched_methods()
            .map(|method| classes::Class::dispatcher_name(&class.name, &method.name))
            .chain(std::iter::once(classes::Class::cast_name(&class.name)));
        for name in names {
            if own.contains(&name) || !taken.insert(name.clone()) {
                continue;
            }
            let Some(imported) = first_imported.get(name.as_str()) else {
                continue;
            };
            if let Some(mut complete) = classes.complete(&name, imported) {
                if matches!(helper(&name), Some(Helper::Dispatch { .. })) {
                    procedural::dispatch_in(tree, &mut complete);
                }
                subroutines.push(Arc::new(complete));
            }
        }
    }
}

/// Take the inline randomizations of the classes the package sees, for
/// its requests and those of the scopes that hand theirs over, which an
/// analysis of the package lowers whether its code calls them or not
/// (see `randomization::inline_subroutines`): the scope that asked for
/// one lowered them as the package would.
fn link_inline_randomizations(
    subroutines: &mut Vec<Arc<Subroutine>>,
    session: &Session,
    own: &[classes::constraints::InlineRequest],
    classes: &Classes<'_>,
    view: &scope::ScopeSymbols,
) -> Result<(), Unlinkable> {
    let mut requests: Vec<&classes::constraints::InlineRequest> = own.iter().collect();
    for request in &view.inline_randomizations {
        if !requests.iter().any(|known| known.key == request.key) {
            requests.push(request);
        }
    }
    if requests.is_empty() {
        return Ok(());
    }
    let mut known: HashSet<String> = subroutines
        .iter()
        .map(|subroutine| subroutine.name.clone())
        .collect();
    let mut first_imported: HashMap<&str, &Arc<Subroutine>> = HashMap::default();
    for subroutine in &view.subroutines {
        first_imported
            .entry(subroutine.name.as_str())
            .or_insert(subroutine);
    }
    let mut taken = Vec::new();
    for request in requests {
        let derived = classes
            .descendants(&request.class.name)
            .filter(|class| class.name != request.class.name)
            .filter(|class| {
                class.check_randomize(&session.types).is_ok()
                    && class.check_constraint_program().is_ok()
            });
        for class in std::iter::once(&request.class).chain(derived) {
            if class.check_randomize(&session.types).is_err() {
                continue;
            }
            let name = format!("{}::$inline_randomize@{}", class.name, request.key);
            let names = std::iter::once(name.clone())
                .chain((!request.inputs.is_empty()).then(|| format!("{name}$prepare")));
            for name in names {
                if !known.insert(name.clone()) {
                    continue;
                }
                let subroutine = first_imported
                    .get(name.as_str())
                    .ok_or(Unlinkable("inline randomization nothing lowered"))?;
                taken.push(Arc::clone(subroutine));
            }
        }
    }
    subroutines.extend(taken);
    Ok(())
}

/// Add to the randomization methods of the package's classes the arms of
/// the classes derived from them that it now sees (IEEE 1800-2023
/// 18.6.2), as lowering the methods with those classes adds them.
fn complete_randomizations(
    subroutines: &mut [Arc<Subroutine>],
    session: &Session,
    classes: &Classes<'_>,
) -> Result<(), Unlinkable> {
    for subroutine in subroutines.iter_mut() {
        complete_randomization(subroutine, session, classes)?;
    }
    Ok(())
}

/// A subroutine as a list holds it: shared by the scopes that take it, or
/// a scope's own.
pub(super) trait HeldSubroutine {
    fn subroutine(&self) -> &Subroutine;
    /// The subroutine to change: a copy of the list's own if it is shared.
    fn subroutine_mut(&mut self) -> &mut Subroutine;
}

impl HeldSubroutine for Arc<Subroutine> {
    fn subroutine(&self) -> &Subroutine {
        self
    }

    fn subroutine_mut(&mut self) -> &mut Subroutine {
        Arc::make_mut(self)
    }
}

impl HeldSubroutine for Subroutine {
    fn subroutine(&self) -> &Subroutine {
        self
    }

    fn subroutine_mut(&mut self) -> &mut Subroutine {
        self
    }
}

/// Another scope's subroutine, copied once it changes.
impl HeldSubroutine for std::borrow::Cow<'_, Subroutine> {
    fn subroutine(&self) -> &Subroutine {
        self
    }

    fn subroutine_mut(&mut self) -> &mut Subroutine {
        self.to_mut()
    }
}

/// Complete `subroutine`, if it is a randomization method of one of
/// `classes`, as [`complete_randomizations`] does. Arms it adds before
/// failing stay: each is one lowering the method adds.
pub(super) fn complete_randomization(
    subroutine: &mut impl HeldSubroutine,
    session: &Session,
    classes: &Classes<'_>,
) -> Result<(), Unlinkable> {
    // The name of a randomization method is its class's with the
    // method after the last `::` (`randomization::lower_methods`; the
    // key of an inline randomization is a number). The class's name
    // itself may contain `randomize` or `rand_mode`.
    let Some((owner, suffix)) = subroutine.subroutine().name.rsplit_once("::") else {
        return Ok(());
    };
    let inline = suffix.starts_with("$inline_randomize@");
    if !(inline || suffix == "randomize" || suffix == "rand_mode") {
        return Ok(());
    }
    let Some(class) = classes.get(owner) else {
        return Ok(());
    };
    let suffix = suffix.to_owned();
    complete_hooks(subroutine, class, classes, session)?;
    let Some(items) = randomization_items(subroutine.subroutine()) else {
        return Ok(());
    };
    let covered = items
        .iter()
        .flat_map(|item| &item.labels)
        .filter_map(class_label)
        .collect::<HashSet<_>>();
    let missing = classes
        .descendants(&class.name)
        .filter(|derived| derived.name != class.name && !covered.contains(&derived.id))
        .filter(|derived| !(inline && derived.check_constraint_program().is_err()))
        .filter(|derived| suffix == "rand_mode" || derived.check_randomize(&session.types).is_ok())
        .collect::<Vec<_>>();
    if missing.is_empty() {
        return Ok(());
    }
    let template = items.iter().find_map(|item| {
        let id = item.labels.iter().find_map(class_label)?;
        let target = classes.descendants(&class.name).find(|c| c.id == id)?;
        Some((item.clone(), target.name.clone()))
    });
    let mut arms = Vec::new();
    for derived in missing {
        let label = CaseLabel::Value(Expr::Literal(format!("32'd{}", derived.id)));
        let body = match &template {
            Some((item, target)) => {
                let mut body = item.body.clone();
                retarget_calls(&mut body, target, &derived.name);
                body
            }
            None if !inline => {
                plain_randomization_arm(subroutine.subroutine(), &derived.name, &suffix)
                    .ok_or(Unlinkable("randomization without receiver"))?
            }
            None => return Err(Unlinkable("inline randomization without an arm")),
        };
        arms.push(CaseItemBase {
            labels: vec![label],
            body,
        });
    }
    if let Some(items) = randomization_items_mut(subroutine.subroutine_mut()) {
        items.extend(arms);
    }
    Ok(())
}

/// Add to the dispatches of a randomization method of `class` on the class
/// of each object it visits, which call the randomize hooks of the objects
/// (IEEE 1800-2023 18.6.2), the arms of the classes it now sees: those of
/// the objects of the classes of its `rand` handles, through any depth of
/// handles (see `classes::rand_member_classes` and `classes::hook_targets`).
fn complete_hooks(
    subroutine: &mut impl HeldSubroutine,
    class: &classes::Class,
    classes: &Classes<'_>,
    session: &Session,
) -> Result<(), Unlinkable> {
    let table = &session.types;
    if !class.has_rand_objects(table) {
        return Ok(());
    }
    let handle_classes = |class: &classes::Class| {
        class
            .properties
            .iter()
            .filter(|property| property.rand_object(table))
            .filter_map(|property| property.r#type.class_in(table).map(|name| name.to_string()))
            .collect::<Vec<_>>()
    };
    let mut pending = handle_classes(class);
    let mut seen = HashSet::default();
    let mut ids = HashSet::default();
    let mut members = Vec::new();
    while let Some(name) = pending.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        for member in classes.descendants(&name) {
            if ids.insert(member.id) {
                pending.extend(handle_classes(member));
                members.push(member);
            }
        }
    }
    let targets = ["pre_randomize", "post_randomize"].map(|hook| {
        members
            .iter()
            .filter_map(|member| {
                member.method(hook).map(|method| {
                    (
                        member.id,
                        classes::Class::subroutine_name(&method.owner, &method.name),
                    )
                })
            })
            .collect::<Vec<_>>()
    });
    // The dispatches on the class of a visited object, the pre_randomize
    // hooks' before the post_randomize hooks'.
    let this = subroutine
        .subroutine()
        .params
        .first()
        .map(|param| param.name.clone());
    let visited = |stmt: &Stmt| match stmt {
        Stmt::Case {
            selector:
                Expr::Call {
                    callee: Callee::Object(op),
                    args,
                    ..
                },
            ..
        } if matches!(**op, ObjectOp::ClassOf) => match args.first() {
            Some(Some(Expr::Ident(object))) if Some(object) != this.as_ref() => {
                Some(object.clone())
            }
            _ => None,
        },
        _ => None,
    };
    let mut found = Vec::new();
    for stmt in &subroutine.subroutine().body {
        stmt.walk(&mut |stmt| {
            if let (Some(object), Stmt::Case { items, .. }) = (visited(stmt), stmt) {
                let covered = items
                    .iter()
                    .flat_map(|item| &item.labels)
                    .filter_map(class_label)
                    .collect::<HashSet<_>>();
                found.push((object, covered));
            }
        });
    }
    if found.is_empty() {
        return Ok(());
    }
    if found.len() != 2 {
        return Err(Unlinkable("randomize hooks"));
    }
    let arms: Vec<Vec<CaseItemBase<Expr, LValue>>> = found
        .iter()
        .zip(&targets)
        .map(|((object, covered), targets)| {
            targets
                .iter()
                .filter(|(id, _)| !covered.contains(id))
                .map(|(id, target)| CaseItemBase {
                    labels: vec![CaseLabel::Value(Expr::Literal(format!("32'd{id}")))],
                    body: vec![Stmt::Call {
                        name: target.clone(),
                        args: vec![Some(Expr::Ident(object.clone()))],
                        arg_order: Vec::new(),
                    }],
                })
                .collect()
        })
        .collect();
    if arms.iter().all(Vec::is_empty) {
        return Ok(());
    }
    let mut arms = arms.into_iter();
    for stmt in &mut subroutine.subroutine_mut().body {
        stmt.walk_mut(&mut |stmt| {
            if visited(stmt).is_some()
                && let Stmt::Case { items, .. } = stmt
                && let Some(added) = arms.next()
            {
                items.extend(added);
            }
        });
    }
    Ok(())
}

/// The class identifier a label of a dispatch on the class of an object
/// selects.
fn class_label(label: &CaseLabel<Expr>) -> Option<u32> {
    match label {
        CaseLabel::Value(Expr::Literal(literal)) => literal.strip_prefix("32'd")?.parse().ok(),
        _ => None,
    }
}

/// The dispatch on the class of the object a randomization method starts
/// with (see `randomization::lower_methods`).
fn randomization_items(subroutine: &Subroutine) -> Option<&Vec<CaseItemBase<Expr, LValue>>> {
    let dispatch = match subroutine.body.first()? {
        Stmt::If { then_body, .. } => then_body.first()?,
        stmt => stmt,
    };
    match dispatch {
        Stmt::Case {
            selector:
                Expr::Call {
                    callee: Callee::Object(op),
                    ..
                },
            items,
            default: None,
            ..
        } if matches!(**op, ObjectOp::ClassOf) => Some(items),
        _ => None,
    }
}

fn randomization_items_mut(
    subroutine: &mut Subroutine,
) -> Option<&mut Vec<CaseItemBase<Expr, LValue>>> {
    let dispatch = match subroutine.body.first_mut()? {
        Stmt::If { then_body, .. } => then_body.first_mut()?,
        stmt => stmt,
    };
    match dispatch {
        Stmt::Case {
            selector:
                Expr::Call {
                    callee: Callee::Object(op),
                    ..
                },
            items,
            default: None,
            ..
        } if matches!(**op, ObjectOp::ClassOf) => Some(items),
        _ => None,
    }
}

/// The arm of a randomization method that calls the method of class
/// `derived` for its objects, with the method's receiver and argument (see
/// `randomization::lower_methods`).
fn plain_randomization_arm(
    subroutine: &Subroutine,
    derived: &str,
    method: &str,
) -> Option<Vec<Stmt>> {
    let [this, argument] = subroutine.params.as_slice() else {
        return None;
    };
    let args = vec![
        Some(Expr::Ident(this.name.clone())),
        Some(Expr::Ident(argument.name.clone())),
    ];
    let name = classes::Class::subroutine_name(derived, method);
    Some(if method == "randomize" {
        vec![Stmt::Return(Some(Expr::Call {
            callee: Callee::Subroutine(name),
            args,
            arg_order: Vec::new(),
        }))]
    } else {
        vec![
            Stmt::Call {
                name,
                args,
                arg_order: Vec::new(),
            },
            Stmt::Return(None),
        ]
    })
}

/// `body`, an arm that calls the method of class `from`, calling that of
/// class `to` instead.
fn retarget_calls(body: &mut [Stmt], from: &str, to: &str) {
    let retarget = |name: &mut String| {
        if let Some(rest) = name.strip_prefix(from) {
            *name = format!("{to}{rest}");
        }
    };
    for stmt in body {
        stmt.walk_mut(&mut |stmt| match stmt {
            Stmt::Call { name, .. } => retarget(name),
            Stmt::Return(Some(Expr::Call {
                callee: Callee::Subroutine(name),
                ..
            }))
            | Stmt::Assign {
                rhs:
                    Expr::Call {
                        callee: Callee::Subroutine(name),
                        ..
                    },
                ..
            } => retarget(name),
            _ => {}
        });
    }
}

/// The first difference between `linked`, the state module of a package
/// that [`Module::link_package`] linked, and `analyzed`, the one an analysis
/// of the package made, if any, after normalizing what the order of the
/// analyses decides:
/// - the subroutines, locals, signals and DPI imports are compared as sets,
///   by their names, since the order a scope adds them in follows the
///   order it reaches them in;
/// - the arms of a dispatch on the class of an object (a dispatcher, a
///   `$cast` helper, a randomization method) are compared as the body each
///   class identifier selects, whatever arms hold the identifiers: a
///   dispatch that another adds classes to has one arm more for them, which
///   selects the bodies a fresh one selects in one arm;
/// - the count in the name of a local that its scope numbers in the order
///   it declares them (`name%count%hash@ordinal`, and the count its source
///   name ends with, `name%count`) is left out: the hash of the owner and
///   the ordinal tell the local apart, its number in the session that
///   lowered it does not;
/// - a local that no subroutine, process or assignment of the module
///   names, by its exact name, is left out: no code reads or writes it.
///   Those are the copies of a package's own locals that its analysis
///   imports again from what it handed over itself.
///
/// Everything else is compared as it is: the processes, assignments,
/// ports, parameters and instances in their order, and every statement of
/// every subroutine but the order of those arms.
#[cfg(debug_assertions)]
pub(in crate::ast) fn difference(
    linked: &crate::ir::Module,
    analyzed: &crate::ir::Module,
) -> Option<String> {
    fn uncounted(text: String) -> String {
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                let digits = bytes[index + 1..]
                    .iter()
                    .take_while(|byte| byte.is_ascii_digit())
                    .count();
                if digits > 0 && bytes.get(index + 1 + digits) == Some(&b'%') {
                    out.push_str("%#%");
                    index += digits + 2;
                    continue;
                }
                // The count a source name ends with (`update%41`).
                if digits > 0 && bytes.get(index + 1 + digits) == Some(&b'"') {
                    out.push_str("%#");
                    index += digits + 1;
                    continue;
                }
            }
            let next = text[index..].chars().next().expect("a character");
            out.push(next);
            index += next.len_utf8();
        }
        out
    }
    fn dispatches_by_class(body: &mut [crate::ir::Stmt]) {
        for stmt in body {
            stmt.walk_mut(&mut |stmt| {
                if let crate::ir::Stmt::Case {
                    selector:
                        crate::ir::Expr::Call {
                            callee: crate::ir::Callee::Object(op),
                            ..
                        },
                    items,
                    ..
                } = stmt
                    && matches!(**op, crate::ir::ObjectOp::ClassOf)
                {
                    let mut flat: Vec<_> = std::mem::take(items)
                        .into_iter()
                        .flat_map(|item| {
                            item.labels.into_iter().map(move |label| {
                                crate::procedural::CaseItemBase {
                                    labels: vec![label],
                                    body: item.body.clone(),
                                }
                            })
                        })
                        .collect();
                    flat.sort_by_cached_key(|item| format!("{:?}", item.labels));
                    *items = flat;
                }
            });
        }
    }
    fn subroutines(module: &crate::ir::Module) -> std::collections::BTreeMap<String, String> {
        module
            .subroutines()
            .iter()
            .map(|subroutine| {
                let mut subroutine = (**subroutine).clone();
                dispatches_by_class(&mut subroutine.body);
                (
                    uncounted(subroutine.name.clone()),
                    uncounted(format!("{subroutine:?}")),
                )
            })
            .collect()
    }
    fn sorted<T: std::fmt::Debug>(items: impl Iterator<Item = T>) -> Vec<String> {
        let mut texts: Vec<String> = items.map(|item| uncounted(format!("{item:?}"))).collect();
        texts.sort();
        texts
    }
    fn first(label: &str, linked: &[String], analyzed: &[String]) -> Option<String> {
        if linked == analyzed {
            return None;
        }
        let only_linked: Vec<_> = linked
            .iter()
            .filter(|item| !analyzed.contains(item))
            .collect();
        let only_analyzed: Vec<_> = analyzed
            .iter()
            .filter(|item| !linked.contains(item))
            .collect();
        let shorten = |text: &&String| text.chars().take(400).collect::<String>();
        Some(format!(
            "{label}: {} only linked, {} only analyzed; first linked {:?}; first analyzed {:?}",
            only_linked.len(),
            only_analyzed.len(),
            only_linked.first().map(shorten),
            only_analyzed.first().map(shorten),
        ))
    }
    let (linked_subroutines, analyzed_subroutines) = (subroutines(linked), subroutines(analyzed));
    if linked_subroutines != analyzed_subroutines {
        let names = |map: &std::collections::BTreeMap<String, String>| {
            map.keys().cloned().collect::<Vec<_>>()
        };
        if let Some(difference) = first(
            "subroutine names",
            &names(&linked_subroutines),
            &names(&analyzed_subroutines),
        ) {
            return Some(difference);
        }
        let (name, text) = linked_subroutines
            .iter()
            .find(|(name, text)| analyzed_subroutines.get(*name) != Some(*text))
            .expect("a differing subroutine");
        let other = &analyzed_subroutines[name];
        let at = text
            .bytes()
            .zip(other.bytes())
            .position(|(a, b)| a != b)
            .unwrap_or(text.len().min(other.len()));
        let start = at.saturating_sub(200);
        let window = |text: &str| {
            text.get(start..(at + 200).min(text.len()))
                .unwrap_or("")
                .to_owned()
        };
        return Some(format!(
            "subroutine {name}: linked …{}… analyzed …{}…",
            window(text),
            window(other)
        ));
    }
    // The locals the module's code names.
    let named = |module: &crate::ir::Module| {
        let mut text = String::new();
        for subroutine in module.subroutines() {
            text.push_str(&format!("{subroutine:?}"));
        }
        text.push_str(&format!(
            "{:?}{:?}{:?}{:?}",
            module.initial_processes(),
            module.comb_processes(),
            module.ff_processes(),
            module.assignments()
        ));
        text
    };
    let used_locals = |module: &crate::ir::Module| {
        let text = named(module);
        // Index every substring bounded by quotes once. Scanning all of
        // the formatted method bodies for each local is quadratic on
        // packages with many class specializations.
        let mut fields = text.split('"');
        fields.next();
        fields.next_back();
        let quoted: HashSet<&str> = fields.collect();
        sorted(module.locals().iter().filter(|local| {
            if local.name.contains('"') {
                text.contains(&format!("\"{}\"", local.name))
            } else {
                quoted.contains(local.name.as_str())
            }
        }))
    };
    let signals = |module: &crate::ir::Module| {
        sorted(
            module
                .signals()
                .iter()
                .map(|signal| signal.clone().with_site(None)),
        )
    };
    let ports = |module: &crate::ir::Module| {
        module
            .ports()
            .iter()
            .map(|port| port.clone().with_site(None))
            .collect::<Vec<_>>()
    };
    let checks = [
        ("locals", used_locals(linked), used_locals(analyzed)),
        ("signals", signals(linked), signals(analyzed)),
        (
            "DPI imports",
            sorted(linked.dpi_imports().iter()),
            sorted(analyzed.dpi_imports().iter()),
        ),
    ];
    for (label, linked_items, analyzed_items) in &checks {
        if let Some(difference) = first(label, linked_items, analyzed_items) {
            return Some(difference);
        }
    }
    let rest = |module: &crate::ir::Module| {
        uncounted(format!(
            "{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}",
            module.name(),
            module.parameters(),
            ports(module),
            module.instances(),
            module.assignments(),
            module.comb_processes(),
            module.ff_processes(),
            module.initial_processes(),
            module.declaration_subroutines(),
            module.imported_parameters(),
        ))
    };
    (rest(linked) != rest(analyzed)).then(|| "processes or declarations".to_owned())
}
