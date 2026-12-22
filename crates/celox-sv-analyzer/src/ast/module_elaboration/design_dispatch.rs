//! Dispatchers and `$cast` helpers completed with the classes of the design.
//!
//! A virtual method call dispatches on the class of the object (IEEE
//! 1800-2023 8.20), and `$cast` checks it (8.16), whatever scope runs the
//! code. The scope that declares a class lowers both over the classes it
//! sees, but an object may reach them from code of another scope: an object
//! of a class of the scope that overrides a method of a class it imports, a
//! handle of a base class in a package variable that another scope
//! assigned an object of a class of a package this scope does not use, or
//! the code of an interface instance it binds. The scope adds to each
//! dispatcher and `$cast` helper its code reaches the classes it misses, of
//! the scope, of the scopes it uses and of the design's packages: only
//! those it reaches, so a scope that calls none pays nothing.

use super::reachable_imports::subroutine_calls;
use super::*;

/// What a dispatcher or `$cast` helper is of, from its name (see
/// `classes::Class::dispatcher_name` and `classes::Class::cast_name`).
pub(super) enum Helper<'a> {
    Dispatch { owner: &'a str, method: &'a str },
    Cast { owner: &'a str },
}

pub(super) fn helper(name: &str) -> Option<Helper<'_>> {
    if let Some(owner) = name.strip_suffix("::$cast") {
        return Some(Helper::Cast { owner });
    }
    // A class name may have `::` in its parameters, a method name has not.
    let (owner, method) = name.strip_suffix("$virtual")?.rsplit_once("::")?;
    Some(Helper::Dispatch { owner, method })
}

/// The classes of the design and of the scope's imports, by name, and those
/// with objects, in name order, with those of each class they are or derive
/// from.
pub(super) struct Classes<'a> {
    by_name: HashMap<&'a str, &'a classes::Class>,
    concrete: Vec<&'a classes::Class>,
    descendants: HashMap<&'a str, Vec<usize>>,
}

impl<'a> Classes<'a> {
    pub(super) fn new(
        own: impl IntoIterator<Item = &'a classes::Class>,
        design: Option<&'a packages::DesignSubroutines>,
        imported: &'a scope::ScopeSymbols,
    ) -> Self {
        let mut by_name: HashMap<&str, &classes::Class> = own
            .into_iter()
            .map(|class| (class.name.as_str(), class))
            .collect();
        for class in design
            .into_iter()
            .flat_map(|design| design.classes.values())
            .map(|class| &**class)
            .chain(imported.classes.iter().map(|class| &**class))
            .chain(imported.object_classes.iter().map(|class| &**class))
        {
            by_name.entry(class.name.as_str()).or_insert(class);
        }
        let mut concrete: Vec<_> = by_name
            .values()
            .copied()
            .filter(|class| !class.is_abstract && !class.is_interface)
            .collect();
        concrete.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        let mut classes = Self {
            by_name,
            concrete,
            descendants: HashMap::default(),
        };
        for index in 0..classes.concrete.len() {
            for ancestor in classes.ancestors(classes.concrete[index]) {
                classes.descendants.entry(ancestor).or_default().push(index);
            }
        }
        classes
    }

    /// Class `name`, if it is one of them.
    pub(super) fn get(&self, name: &str) -> Option<&'a classes::Class> {
        self.by_name.get(name).copied()
    }

    /// The classes `class` is, derives from or implements.
    pub(super) fn ancestors(&self, class: &'a classes::Class) -> HashSet<&'a str> {
        let mut ancestors = HashSet::default();
        let mut pending = vec![class];
        let mut seen = HashSet::default();
        while let Some(class) = pending.pop() {
            for name in &class.lineage {
                ancestors.insert(name.as_str());
                let Some(&base) = self.by_name.get(name.as_str()) else {
                    continue;
                };
                for interface in &base.interfaces {
                    ancestors.insert(interface.as_str());
                    if seen.insert(interface.as_str())
                        && let Some(&interface) = self.by_name.get(interface.as_str())
                    {
                        pending.push(interface);
                    }
                }
            }
        }
        ancestors
    }

    /// The classes with objects that are `ancestor`, derive from it or
    /// implement it, in name order.
    pub(super) fn descendants(
        &self,
        ancestor: &str,
    ) -> impl Iterator<Item = &'a classes::Class> + '_ {
        self.descendants
            .get(ancestor)
            .into_iter()
            .flatten()
            .map(|&index| self.concrete[index])
    }

    /// Randomization method `subroutine` (see [`super::link::complete_randomization`])
    /// with the arms of these classes it misses added, if it misses any.
    pub(super) fn complete_randomization(
        &self,
        subroutine: &Subroutine,
        session: &Session,
    ) -> Option<Subroutine> {
        let mut held = std::borrow::Cow::Borrowed(subroutine);
        // Arms added before a method the link step cannot complete stay.
        let _ = super::link::complete_randomization(&mut held, session, self);
        match held {
            std::borrow::Cow::Owned(complete) => Some(complete),
            std::borrow::Cow::Borrowed(_) => None,
        }
    }

    /// `helper` with the arms or classes it misses added, if it misses any.
    pub(super) fn complete(&self, name: &str, helper: &Subroutine) -> Option<Subroutine> {
        let covered = procedural::case_ids(&helper.body);
        match self::helper(name)? {
            Helper::Dispatch { owner, method } => {
                let mut targets: Vec<(String, Vec<u32>)> = Vec::new();
                for class in self.descendants(owner) {
                    if covered.contains(&class.id) {
                        continue;
                    }
                    let Some(implementation) = class.method(method) else {
                        continue;
                    };
                    let target = classes::Class::subroutine_name(&implementation.owner, method);
                    match targets.iter_mut().find(|(known, _)| *known == target) {
                        Some((_, ids)) => ids.push(class.id),
                        None => targets.push((target, vec![class.id])),
                    }
                }
                if targets.is_empty() {
                    return None;
                }
                let mut helper = helper.clone();
                procedural::extend_dispatch(&mut helper, &targets);
                Some(helper)
            }
            Helper::Cast { owner } => {
                let ids: Vec<u32> = self
                    .descendants(owner)
                    .filter(|class| !covered.contains(&class.id))
                    .map(|class| class.id)
                    .collect();
                if ids.is_empty() {
                    return None;
                }
                let mut helper = helper.clone();
                procedural::extend_cast(&mut helper, &ids);
                Some(helper)
            }
        }
    }
}

impl ScopeElaboration<'_> {
    /// Complete the dispatchers and `$cast` helpers of the classes the scope
    /// imports with the classes it sees that they miss: its own, which
    /// derive from them, and those of other scopes it uses. A module then
    /// adds to each one its code reaches, its own or one it imports, the
    /// classes of the design it misses. The overrides the added arms call
    /// are reached through them, as a package subroutine the scope does not
    /// import is (see [`Self::reachable_imports`]).
    pub(super) fn complete_dispatchers(
        &mut self,
        syntax_tree: &AnalysisContext<'_>,
        session: &mut Session,
    ) {
        let design = self.imported.design_subroutines.0.clone();
        let imported = self.imported;
        let complete_design = !self.is_package
            && design
                .as_ref()
                .is_some_and(|design| !design.classes.is_empty());
        if imported.classes.is_empty() && imported.object_classes.is_empty() && !complete_design {
            return;
        }
        let own_classes = classes::scope_classes(syntax_tree, session, &self.const_env);
        let mut first_imported: HashMap<&str, &Subroutine> = HashMap::default();
        for subroutine in &imported.subroutines {
            first_imported
                .entry(subroutine.name.as_str())
                .or_insert(subroutine);
        }
        let own: HashMap<String, usize> = self
            .subroutines
            .iter()
            .enumerate()
            .map(|(index, subroutine)| (subroutine.name.clone(), index))
            .collect();
        // The helpers of the imported classes, which the scope that declares
        // them lowered over the classes it saw, with the classes the scope
        // sees: they become the scope's own.
        let mut completed: Vec<Subroutine> = Vec::new();
        let mut taken: HashMap<String, usize> = HashMap::default();
        let visible = Classes::new(&own_classes, None, imported);
        if !imported.classes.is_empty() || !imported.object_classes.is_empty() {
            for class in imported.classes.iter().chain(&imported.object_classes) {
                let names = class
                    .dispatched_methods()
                    .map(|method| classes::Class::dispatcher_name(&class.name, &method.name))
                    .chain(std::iter::once(classes::Class::cast_name(&class.name)));
                for name in names {
                    if own.contains_key(&name) || taken.contains_key(&name) {
                        continue;
                    }
                    let Some(helper) = first_imported.get(name.as_str()) else {
                        continue;
                    };
                    if let Some(mut complete) = visible.complete(&name, helper) {
                        // As the scope dispatches, as one that lowers it
                        // does.
                        if matches!(self::helper(&name), Some(Helper::Dispatch { .. })) {
                            procedural::dispatch_in(syntax_tree, &mut complete);
                        }
                        taken.insert(name, completed.len());
                        completed.push(complete);
                    }
                }
            }
        }
        // The randomization methods of a package's classes, which a lowering
        // of the package's classes made before the full specializations it
        // names handed over the classes derived from them may hold (a
        // lowering of the package's classes is reused), get the arms of
        // those classes, as the link step adds them (see `link::link_own`).
        if self.is_package {
            for subroutine in &mut self.subroutines {
                // A method the link step cannot complete is left as it was
                // lowered; the link step then analyzes the package again.
                let _ = super::link::complete_randomization(subroutine, session, &visible);
            }
        }
        if complete_design {
            let full = Classes::new(&own_classes, design.as_deref(), imported);
            // A helper of the scope's own is reached only through a call.
            let mut pending: Vec<String> = self
                .own_calls_except(|subroutine| helper(&subroutine.name).is_some())
                .into_iter()
                .map(str::to_owned)
                .collect();
            let mut reached: HashSet<String> = pending.iter().cloned().collect();
            while let Some(name) = pending.pop() {
                let subroutine = match (taken.get(&name), own.get(&name)) {
                    (Some(&index), _) => &completed[index],
                    (None, Some(&index)) => &self.subroutines[index],
                    (None, None) => {
                        match first_imported.get(name.as_str()).copied().or_else(|| {
                            design
                                .as_ref()?
                                .subroutines
                                .get(&name)
                                .map(|subroutine| &**subroutine)
                        }) {
                            Some(subroutine) => subroutine,
                            None => continue,
                        }
                    }
                };
                // A randomization method the module's code reaches, its own or
                // another scope's, also gets the arms of the classes of the
                // design (IEEE 1800-2023 18.6.2): an object of a class
                // another package derives may be randomized through a
                // handle of its base class.
                let complete = if helper(&name).is_some() {
                    full.complete(&name, subroutine)
                } else {
                    full.complete_randomization(subroutine, session)
                };
                let mut calls = Vec::new();
                subroutine_calls(complete.as_ref().unwrap_or(subroutine), &mut calls);
                let calls: Vec<String> = calls.into_iter().map(str::to_owned).collect();
                if let Some(complete) = complete {
                    match taken.get(&name) {
                        Some(&index) => completed[index] = complete,
                        None => {
                            taken.insert(name, completed.len());
                            completed.push(complete);
                        }
                    }
                }
                for call in calls {
                    if reached.insert(call.clone()) {
                        pending.push(call);
                    }
                }
            }
        }
        for subroutine in completed {
            match own.get(&subroutine.name) {
                Some(&index) => self.subroutines[index] = subroutine,
                None => self.subroutines.push(subroutine),
            }
        }
    }
}
