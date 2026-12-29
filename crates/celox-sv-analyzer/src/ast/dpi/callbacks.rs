//! Bind the declarations that native DPI adapters need before elaborating
//! executable bodies. Use the same type binding and ABI as ordinary imports.
use super::*;
use crate::source_tree::ScopeHandle;
use celox_sv_syntax::{BodyItemKind, Declarations, Dimension, TypeId, Unit, UnitKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallbackField {
    pub name: String,
    pub ty: CallbackType,
}

/// The declaration and C storage of a callback port. Separate the
/// strides from the source type so callers that only need the prototype
/// can continue to use [`CallbackScope::resolve`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallbackLayout {
    pub ty: CallbackType,
    /// Enclosing arrays per leaf, innermost first, as for
    /// [`DpiArgument::record_arrays`].
    pub record_arrays: Vec<Vec<DpiRecordArray>>,
}

/// The array bounds are part of linkage compatibility even when the
/// corresponding C prototypes both use the same pointer type (35.5.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallbackType {
    pub abi: DpiType,
    pub structure: Option<Arc<DpiStructure>>,
    pub enumeration: bool,
    pub packed: Vec<(i128, i128)>,
    pub open_packed: bool,
    pub unpacked: Vec<Option<(i32, i32)>>,
    pub fields: Vec<CallbackField>,
    pub record_name: Option<String>,
}

// A default value describes only the instances that use it. Even when
// every parameter has a default, an override can change a C record layout.
#[derive(Default)]
struct Hierarchy {
    roots: HashSet<String>,
    conditional: HashSet<(usize, usize)>,
    parents: HashMap<String, Vec<(usize, ScopeHandle)>>,
    nested: HashSet<(usize, usize)>,
    implicit: HashMap<(usize, usize), Vec<String>>,
}

impl Hierarchy {
    // An unrelated root can give an otherwise shared instance a different
    // set of parameter values. Only follow edges from the selected design.
    fn restrict_to_tops(&mut self, trees: &[SyntaxTree], tops: HashSet<String>) {
        let module = |(file, handle): (usize, ScopeHandle)| {
            let tree = &trees[file];
            tree.module_key(handle.unit(tree.declarations()).unwrap())
        };
        let mut children = HashMap::default();
        for (child, parents) in &self.parents {
            for &parent in parents {
                children
                    .entry(module(parent))
                    .or_insert_with(Vec::new)
                    .push(child.as_str());
            }
        }
        let mut reachable = HashSet::default();
        let mut pending: Vec<_> = tops.iter().map(String::as_str).collect();
        while let Some(name) = pending.pop() {
            if reachable.insert(name.to_owned())
                && let Some(edges) = children.remove(name)
            {
                pending.extend(edges);
            }
        }
        self.parents.retain(|_, parents| {
            parents.retain(|&parent| reachable.contains(module(parent)));
            !parents.is_empty()
        });
        self.roots = tops;
    }

    fn includes(&self, tree: &SyntaxTree, unit: &Unit) -> bool {
        let name = tree.module_key(unit);
        self.roots.is_empty()
            || unit.kind == UnitKind::Package
            || self.roots.contains(name)
            || self.parents.contains_key(name)
    }

    // A direct path to a root proves the declaration is present. Otherwise
    // check active generate items before recording even a plain import.
    fn needs_instance_check(&self, trees: &[SyntaxTree], name: &str) -> bool {
        let mut seen = HashSet::default();
        let mut pending = vec![name];
        while let Some(child) = pending.pop() {
            if !seen.insert(child) {
                continue;
            }
            let Some(parents) = self.parents.get(child) else {
                return false;
            };
            if self.roots.contains(child) {
                return false;
            }
            for &(file, handle) in parents {
                let tree = &trees[file];
                let syntax = tree.declarations();
                let parent = handle.unit(syntax).unwrap();
                let implicit = self
                    .implicit
                    .get(&(file, parent.tokens.start))
                    .is_some_and(|names| names.iter().any(|name| name == child));
                if implicit
                    || parent.items.iter().any(|&item| {
                        matches!(syntax.body_item(item).kind, BodyItemKind::Instance(id)
                        if tree.instantiated_key(syntax.instantiation(id)) == child)
                    })
                {
                    pending.push(tree.module_key(parent));
                }
            }
        }
        true
    }

    fn ancestors(&self, trees: &[SyntaxTree], name: &str) -> Vec<(usize, ScopeHandle)> {
        let mut result = Vec::new();
        let mut seen = HashSet::default();
        let mut pending = vec![name];
        while let Some(child) = pending.pop() {
            for &(file, handle) in self.parents.get(child).into_iter().flatten() {
                if seen.insert((file, handle)) {
                    let parent = handle.unit(trees[file].declarations()).unwrap();
                    pending.push(trees[file].module_key(parent));
                    result.push((file, handle));
                }
            }
        }
        result
    }
}

pub struct CallbackScopes {
    hierarchy: Hierarchy,
    top_parameters: HashMap<String, Vec<ParameterOverride>>,
    bindings: Box<interfaces::NativeInterfacePlan>,
    trees: Vec<SyntaxTree>,
    packages: packages::Packages,
}

pub struct CallbackScope {
    instances: Vec<InstanceScope>,
}

// Two parents with identical parameters can pass different defparams
// on to their children. Keep the unresolved suffix in the specialization
// key until that instance is reached (23.10.1).
#[derive(Clone, Default, PartialEq, Eq, Hash)]
struct Specialization {
    parameters: Vec<ParameterOverride>,
    forwarded: Vec<(DefparamTarget, ParameterOverride)>,
}

impl Specialization {
    fn of_child(
        child: &Instance,
        inherited: Vec<(DefparamTarget, ParameterOverride)>,
    ) -> Converted<Vec<Self>> {
        let mut groups = std::collections::BTreeMap::new();
        for (target, value) in inherited {
            groups
                .entry(target.element)
                .or_insert_with(Vec::new)
                .push((target, value));
        }
        if let Some(local) = &child.defparams {
            for (target, value) in local.forwarded() {
                let parameter = ParameterOverride {
                    name: value.name().to_owned(),
                    value: value.value().cloned(),
                    bound_type: value.bound_type().cloned(),
                    bound_pattern: value.bound_pattern().cloned(),
                };
                groups
                    .entry(target.element)
                    .or_default()
                    .push((target.clone(), parameter));
            }
        }
        // All array elements with no assignments share one layout. Avoid
        // expanding a large instance array just to discover its prototype.
        let count = match child.array_range() {
            Some((left, right)) => instances::instance_count(left, right)?,
            None => 1,
        };
        if groups.len() < count {
            groups.entry(None).or_default();
        }
        let mut variants = Vec::new();
        for mut assignments in groups.into_values() {
            assignments.sort_by_key(|(target, _)| target.position);
            let mut parameters = child.parameter_overrides.clone();
            let mut forwarded = Vec::new();
            for (target, value) in assignments {
                if !target.reached() {
                    forwarded.push((target, value));
                } else if child
                    .defparams
                    .as_ref()
                    .is_none_or(|local| local.accepts(&value.name, target.position))
                {
                    parameters.retain(|p| p.name != value.name);
                    parameters.push(value);
                }
            }
            parameters.sort_by(|a, b| a.name.cmp(&b.name));
            variants.push(Self {
                parameters,
                forwarded,
            });
        }
        Ok(variants)
    }
}

struct InstanceScope {
    tree: SyntaxTree,
    session: Session,
    imported: Arc<scope::ScopeSymbols>,
    functions: const_functions::ConstantFunctions,
    dimensions: PackedDimensions,
    generated: Vec<generate::Item>,
}

fn original<'a>(plan: &'a interfaces::NativeInterfacePlan, key: &'a str) -> &'a str {
    plan.modules
        .get(key)
        .map_or(key, |module| module.original.as_str())
}

impl CallbackScopes {
    pub fn parse(sources: &[(String, std::path::PathBuf)]) -> Converted<Self> {
        Self::parse_for_design(sources, &[], &[])
    }

    /// Select callback specializations under the requested SV roots or
    /// configuration. An empty list keeps every root.
    pub fn parse_for_design(
        sources: &[(String, std::path::PathBuf)],
        tops: &[&str],
        parameters: &[(String, ConstExpr)],
    ) -> Converted<Self> {
        // Resolve the same configuration as the frontend before selecting
        // declarations. An escaped module name can itself end in ":config".
        let mut bindings = Box::<interfaces::NativeInterfacePlan>::default();
        let (configuration, trees) = if let [top] = tops
            && !top.starts_with('\\')
            && let Some(name) = top.strip_suffix(":config")
        {
            let files: Vec<_> = sources
                .iter()
                .map(|(text, path)| (text.as_str(), path.as_path()))
                .collect();
            let mut parsed = crate::ParsedSource::parse_units(&files, false)?;
            let plan = crate::ConfigurationPlan::resolve(&parsed, name)?;
            // Cell clauses bind the authored names first. The paths below
            // give each explicitly selected parent its own specialization.
            for source in &mut parsed {
                source.bind_configuration(&plan)?;
            }
            let files: Vec<_> = parsed.iter().collect();
            plan.specialize_instances(&files, &mut bindings, &mut Default::default(), None)?;
            let trees = parsed.iter().map(|source| source.tree().clone()).collect();
            (Some(plan), trees)
        } else {
            let mut trees: Vec<_> = sources
                .iter()
                .map(|(text, path)| crate::source_tree::parse_source(text, path))
                .collect::<Result<_, _>>()?;
            crate::source_tree::qualify_nested(&mut trees);
            (None, trees)
        };
        let configured;
        let tops = if let Some(plan) = &configuration {
            configured = plan.tops.iter().map(String::as_str).collect::<Vec<_>>();
            &configured[..]
        } else {
            tops
        };
        if !parameters.is_empty() && tops.len() != 1 {
            return Err(unsupported(
                "DPI parameter overrides require a single top-level module",
            ));
        }
        let mut missing: HashSet<_> = tops
            .iter()
            .map(|name| crate::ast::instances::identifier_key(name))
            .collect();
        let mut roots = HashSet::default();
        let mut needed = HashSet::default();
        let mut units = HashSet::default();
        // Use a conservative graph to find potential ancestors. A path can
        // replace one child of an otherwise shared parent (33.4.1.3).
        let mut configured = HashMap::default();
        for (parent, children) in &bindings.configured_children {
            let owner = original(&bindings, parent);
            let names = configured.entry(owner).or_insert_with(HashSet::default);
            names.extend(children.values().map(|child| original(&bindings, child)));
        }
        let mut hierarchy = Hierarchy::default();
        let mut selected = Vec::new();
        for (file, tree) in trees.iter().enumerate() {
            let syntax = tree.declarations();
            let compilation = tree.compilation_scope();
            if compilation
                .body_membership()?
                .iter()
                .any(|&id| matches!(syntax.body_item(id).kind, BodyItemKind::Dpi(_)))
            {
                units.insert(tree.compilation_path().to_owned());
                needed.extend(imports::ScopeImports::from_scope(&compilation)?.packages);
            }
            let implicit = timescales::implicit_modules(syntax)?;
            for handle in tree.root_scopes()? {
                let Some(unit) = handle.unit(syntax) else {
                    continue;
                };
                if matches!(handle, ScopeHandle::Unit(_)) {
                    hierarchy.nested.insert((file, unit.tokens.start));
                } else if unit.kind.is_module_like() && missing.remove(tree.module_key(unit)) {
                    roots.insert(tree.module_key(unit).to_owned());
                }
                // Registration gives even a time-only child a variable.
                for &id in &unit.children {
                    let child = syntax.unit(id);
                    if !implicit.contains(&child.tokens.start) {
                        continue;
                    }
                    let name = tree.module_key(child);
                    hierarchy
                        .parents
                        .entry(name.to_owned())
                        .or_default()
                        .push((file, handle));
                    hierarchy
                        .implicit
                        .entry((file, unit.tokens.start))
                        .or_default()
                        .push(name.to_owned());
                }
                for &child in configured.get(tree.module_key(unit)).into_iter().flatten() {
                    hierarchy
                        .parents
                        .entry(child.to_owned())
                        .or_default()
                        .push((file, handle));
                }
                for &id in &unit.instantiations {
                    let child = tree.instantiated_key(syntax.instantiation(id));
                    hierarchy
                        .parents
                        .entry(child.to_owned())
                        .or_default()
                        .push((file, handle));
                }
                if !unit.dpi_declarations.is_empty() {
                    selected.push((file, handle));
                }
            }
        }
        if missing.is_empty() && !roots.is_empty() {
            hierarchy.restrict_to_tops(&trees, roots);
            selected.retain(|&(file, handle)| {
                let tree = &trees[file];
                hierarchy.includes(tree, handle.unit(tree.declarations()).unwrap())
            });
        }
        let mut scopes = HashSet::default();
        for &(file, handle) in &selected {
            let syntax = trees[file].declarations();
            let unit = handle.unit(syntax).unwrap();
            scopes.insert((file, handle));
            let generated = unit
                .items
                .iter()
                .filter(|&&id| matches!(syntax.body_item(id).kind, BodyItemKind::Dpi(_)))
                .count()
                < unit.dpi_declarations.len();
            let name = trees[file].module_key(unit);
            // With path-specific bindings a direct edge can be replaced in
            // every live parent. Confirm it before recording even a plain import.
            let conditional = hierarchy.needs_instance_check(&trees, name)
                || (!configured.is_empty()
                    && unit.kind != UnitKind::Package
                    && !hierarchy.roots.contains(name));
            if conditional {
                hierarchy.conditional.insert((file, unit.tokens.start));
            }
            if generated
                || conditional
                || matches!(handle, ScopeHandle::Unit(_))
                || unit.overridable_parameters().next().is_some()
            {
                scopes.extend(hierarchy.ancestors(&trees, trees[file].module_key(unit)));
            }
        }
        for (file, handle) in scopes {
            let tree = &trees[file];
            needed.extend(imports::ScopeImports::from_scope(&tree.scoped(handle)?)?.packages);
            if units.insert(tree.compilation_path().to_owned()) {
                let compilation = tree.compilation_scope();
                needed.extend(imports::ScopeImports::from_scope(&compilation)?.packages);
            }
        }
        let files: Vec<_> = trees
            .iter()
            .map(|tree| (tree, tree.compilation_path()))
            .collect();
        let packages = packages::Packages::analyze_needed(
            &files,
            &needed,
            &units,
            crate::AnalysisOptions {
                allow_mixed_timescales: true,
                ..Default::default()
            },
            true,
        )?;
        let mut top_parameters = HashMap::default();
        for name in &hierarchy.roots {
            let values = match &configuration {
                Some(plan) => plan.top_parameters(name, parameters),
                None => parameters.to_vec(),
            };
            if !values.is_empty() {
                let overrides = values
                    .into_iter()
                    .map(|(key, value)| ParameterOverride::new(key, Some(value)))
                    .collect();
                top_parameters.insert(name.clone(), overrides);
            }
        }
        Ok(Self {
            trees,
            packages,
            hierarchy,
            top_parameters,
            bindings,
        })
    }

    pub fn declarations(&self, file: usize) -> &Declarations {
        self.trees[file].declarations()
    }

    /// Source units and nested units that can own callback registrations.
    /// Lexical instance names distinguish implicit children even when
    /// the only object they gain is a scope registration (H.9.3).
    pub fn registration_units(&self, file: usize) -> Converted<impl Iterator<Item = &Unit>> {
        let syntax = self.declarations(file);
        Ok(syntax
            .all_units()
            .filter(move |unit| self.hierarchy.includes(&self.trees[file], unit)))
    }

    /// An interface's executable members are bound in the module or program
    /// that instantiates it, including through a chain of local interfaces.
    pub fn module_owners<'a>(&'a self, file: usize, unit: &'a Unit) -> Vec<(usize, &'a Unit)> {
        let mut owners = Vec::new();
        let mut seen = HashSet::default();
        let mut pending = vec![(file, unit)];
        while let Some((file, unit)) = pending.pop() {
            if unit.kind.is_module_like() {
                owners.push((file, unit));
            } else if unit.kind == UnitKind::Interface
                && let Some(parents) = self
                    .hierarchy
                    .parents
                    .get(self.trees[file].module_key(unit))
            {
                for &(file, handle) in parents {
                    if seen.insert((file, handle)) {
                        pending.push((file, handle.unit(self.declarations(file)).unwrap()));
                    }
                }
            }
        }
        owners
    }

    /// Bind declarations outside design units in the file's own `$unit`.
    pub fn compilation_scope(&self, file: usize) -> Converted<CallbackScope> {
        Ok(CallbackScope {
            instances: vec![self.bind_tree(
                self.trees[file].compilation_scope(),
                Vec::new(),
                None,
            )?],
        })
    }

    /// A DPI declaration can be absent if the instance or any enclosing
    /// instance is generated. This also affects imports without wrappers.
    pub fn needs_instance_check(&self, file: usize, unit: &Unit) -> bool {
        self.hierarchy
            .conditional
            .contains(&(file, unit.tokens.start))
    }

    /// Collect each specialization and each generate iteration in which
    /// this declaration is active, before assigning its C layout.
    pub fn scope(
        &self,
        file: usize,
        unit: &Unit,
        generated: Option<celox_sv_syntax::BodyItemId>,
    ) -> Converted<Option<CallbackScope>> {
        if !self.hierarchy.includes(&self.trees[file], unit) {
            return Ok(None);
        }
        if generated.is_none()
            && !self.needs_instance_check(file, unit)
            && unit.overridable_parameters().next().is_none()
            && !self.hierarchy.nested.contains(&(file, unit.tokens.start))
        {
            return Ok(Some(CallbackScope {
                instances: vec![self.bind_scope(file, unit, Vec::new(), None)?],
            }));
        }

        // Walk down only the paths that can reach the requested unit.
        let mut definitions = HashMap::default();
        let mut pending = Vec::new();
        let target_name = self.trees[file].module_key(unit);
        definitions.insert(target_name, (file, unit));
        for (file, handle) in self.hierarchy.ancestors(&self.trees, target_name) {
            let parent = handle.unit(self.declarations(file)).unwrap();
            let name = self.trees[file].module_key(parent);
            definitions.insert(name, (file, parent));
            if self.hierarchy.roots.contains(name) || !self.hierarchy.parents.contains_key(name) {
                pending.push((name, Specialization::default(), Vec::new(), None));
            }
        }
        if pending.is_empty() || self.hierarchy.roots.contains(target_name) {
            pending.push((target_name, Specialization::default(), Vec::new(), None));
        }
        let mut prototypes = ModuleInterfaces::default();
        for (&name, &(_, unit)) in &definitions {
            prototypes.insert(
                name.to_owned(),
                ModuleInterface {
                    parameters: unit
                        .overridable_parameters()
                        .map(|p| p.name.spelling.clone())
                        .collect(),
                    ports: Vec::new(),
                },
            );
        }
        for (alias, plan) in &self.bindings.modules {
            if let Some(interface) = prototypes.get(&plan.original).cloned() {
                prototypes.insert(alias.clone(), interface);
            }
        }
        let mut instances = Vec::new();
        let mut seen = HashSet::default();
        while let Some((key, mut bindings, mut path, enclosing)) = pending.pop() {
            let key = if path.is_empty() {
                self.bindings
                    .root_names
                    .get(key)
                    .map_or(key, String::as_str)
            } else {
                key
            };
            let name = original(&self.bindings, key);
            // Only the root gets command-line overrides. Recursive instances
            // use the arguments evaluated in their own parent scope.
            if path.is_empty()
                && let Some(values) = self.top_parameters.get(name)
            {
                bindings.parameters.clone_from(values);
            }
            if !seen.insert((key, bindings.clone(), enclosing.clone())) {
                continue;
            }
            // As in frontend specialization, bound parameter-changing
            // recursion along a path, without limiting sibling instances.
            if path.iter().filter(|&&ancestor| ancestor == name).count() >= 64 {
                return Err(unsupported("recursive DPI-C callback specialization"));
            }
            path.push(name);
            let (file, current) = definitions[name];
            let mut caller =
                self.bind_scope(file, current, bindings.parameters, enclosing.as_deref())?;
            let target = name == target_name;
            if target
                && generated.is_none()
                && !self.bindings.configured_children.contains_key(key)
                && !current.instantiations.iter().any(|&id| {
                    definitions.contains_key(
                        self.trees[file]
                            .instantiated_key(self.declarations(file).instantiation(id)),
                    )
                })
            {
                instances.push(caller);
                continue;
            }
            let tree = AnalysisContext::unspecialized(&caller.tree)
                .importing(caller.imported.clone())
                .with_functions(caller.functions.clone());
            let dims = &caller.dimensions;
            let items = generate::items(
                &tree,
                &mut caller.session,
                &dims.const_env,
                &dims.type_aliases,
            )?;
            let lookup = InterfaceLookup {
                local: &prototypes,
                extra: &ModuleInterfaces::default(),
                configured: Some((&self.bindings, key)),
            };
            // Use ordinary instance binding, including the precedence of
            // configuration assignments over the arguments in the source.
            let children = instances::instances_from_items(
                &tree,
                &mut caller.session,
                dims,
                &lookup,
                &items,
                instances::InstanceBinding::DpiLayout,
            )?;
            let mut inherited = HashMap::default();
            for (target, value) in bindings.forwarded {
                if let Some((index, suffix)) = target.descend_in_scope(&children)? {
                    inherited
                        .entry(index)
                        .or_insert_with(Vec::new)
                        .push((suffix, value));
                }
            }
            for (index, child) in children.iter().enumerate() {
                let name = child.module_name();
                let key = if let Some((alias, _)) = self.bindings.modules.get_key_value(name) {
                    alias.as_str()
                } else if let Some((&name, _)) = definitions.get_key_value(name) {
                    name
                } else {
                    continue;
                };
                let overrides = inherited.remove(&index).unwrap_or_default();
                for specialization in Specialization::of_child(child, overrides)? {
                    pending.push((key, specialization, path.clone(), child.enclosing.clone()));
                }
            }
            // A recursive child can specialize the same declaration again.
            if target {
                if let Some(id) = generated {
                    caller
                        .generated
                        .extend(items.iter().filter(|item| item.id == id).cloned());
                    if caller.generated.is_empty() {
                        continue;
                    }
                }
                instances.push(caller);
            }
        }
        Ok((!instances.is_empty()).then_some(CallbackScope { instances }))
    }

    fn bind_scope(
        &self,
        file: usize,
        unit: &Unit,
        bindings: Vec<ParameterOverride>,
        enclosing: Option<&EnclosingScope>,
    ) -> Converted<InstanceScope> {
        let tree = &self.trees[file];
        let handle = tree
            .root_scopes()?
            .into_iter()
            .find(|h| {
                h.unit(tree.declarations())
                    .is_some_and(|u| u.tokens == unit.tokens)
            })
            .ok_or_else(|| unsupported("nested DPI-C callback scope"))?;
        self.bind_tree(tree.scoped(handle)?, bindings, enclosing)
    }

    fn bind_tree(
        &self,
        tree: SyntaxTree,
        bindings: Vec<ParameterOverride>,
        enclosing: Option<&EnclosingScope>,
    ) -> Converted<InstanceScope> {
        let unit = tree.scope_handle().unit(tree.declarations());
        let mut imported = imports::resolve_nested_imports(
            &tree,
            &self.packages,
            unit.and_then(|_| self.packages.unit(tree.compilation_path())),
            enclosing,
        )?
        .symbols;
        let mut overrides = HashMap::default();
        let mut types = Vec::new();
        let mut patterns = Vec::new();
        for binding in bindings {
            if let Some(ty) = binding.bound_type {
                types.push((binding.name, ty));
            } else if let Some(pattern) = binding.bound_pattern {
                patterns.push((binding.name, pattern));
            } else if let Some(value) = binding.value {
                overrides.insert(binding.name, value);
            }
        }
        if !types.is_empty() {
            imported.type_parameter_bindings = type_parameters::bind(&tree, &types, None)?;
        }
        if !patterns.is_empty() {
            imported.pattern_parameter_bindings = type_parameters::bind_patterns(&tree, &patterns)?;
        }
        let imported = Arc::new(imported);
        let mut session = Session::with_packages(&self.packages, &mut self.packages.design());
        let mut context = AnalysisContext::unspecialized(&tree).importing(imported.clone());
        context.package = callback_package(unit);
        let (functions, dimensions) =
            module_elaboration::callback_declarations(&context, &mut session, &overrides)?;
        Ok(InstanceScope {
            tree,
            session,
            imported,
            functions,
            dimensions,
            generated: Vec::new(),
        })
    }
}

fn callback_package(unit: Option<&Unit>) -> Option<Arc<str>> {
    match unit {
        None => Some(packages::UNIT.into()),
        Some(unit) if unit.kind == UnitKind::Package => Some(unit.name.spelling.as_str().into()),
        _ => None,
    }
}

impl CallbackScope {
    // Bind ambiguous prototype identifiers in the same environments as
    // their types, including generate blocks and parameter overrides.
    fn bind<T>(
        &mut self,
        mut bind: impl FnMut(&AnalysisContext<'_>, &mut Session, &PackedDimensions) -> Converted<T>,
        compatible: impl Fn(&T, &T) -> bool,
    ) -> Converted<T> {
        let mut first = None;
        for instance in &mut self.instances {
            let mut tree = AnalysisContext::unspecialized(&instance.tree)
                .importing(instance.imported.clone())
                .with_functions(instance.functions.clone());
            tree.package = callback_package(
                instance
                    .tree
                    .scope_handle()
                    .unit(instance.tree.declarations()),
            );
            let mut check = |tree: &AnalysisContext<'_>, dims: &PackedDimensions| {
                let value = bind(tree, &mut instance.session, dims)?;
                if let Some(previous) = &first {
                    if !compatible(previous, &value) {
                        return Err(unsupported(
                            "incompatible DPI-C callback layouts across instances",
                        ));
                    }
                } else {
                    first = Some(value);
                }
                Ok(())
            };
            if instance.generated.is_empty() {
                check(&tree, &instance.dimensions)?;
            } else {
                for item in &instance.generated {
                    check(&item.scoped(&tree), &item.dimensions(&instance.dimensions))?;
                }
            }
        }
        Ok(first.expect("at least one active instance"))
    }

    /// Leave UVM context functions on the ordinary import path. Bind the
    /// prototype in its declaring scope so even a shadowed typedef has
    /// exactly the same meaning here and during normal analysis.
    pub fn is_builtin_import(&mut self, id: celox_sv_syntax::DpiId) -> Converted<bool> {
        self.bind(
            |tree, session, dims| {
                let declaration = tree.declarations().dpi_declaration(id);
                if !declaration.import || declaration.kind == celox_sv_syntax::DpiKind::Task {
                    return Ok(false);
                }
                let name = declaration
                    .c_name
                    .as_ref()
                    .unwrap_or(&declaration.name)
                    .value();
                if !BUILTINS.iter().any(|(candidate, ..)| *candidate == name) {
                    return Ok(false);
                }
                Ok(import(id, tree, session, dims)?.builtin().is_some())
            },
            PartialEq::eq,
        )
    }

    /// A lone prototype identifier names a port unless a type is visible.
    pub fn is_port_name(&mut self, id: TypeId) -> Converted<bool> {
        self.bind(
            |tree, session, dims| {
                Ok(classes::prototype_type_as_name(id, tree, session, dims).is_some())
            },
            PartialEq::eq,
        )
    }

    pub fn resolve(
        &mut self,
        id: TypeId,
        dimensions: &[Dimension],
        result: bool,
    ) -> Converted<CallbackType> {
        Ok(self.resolve_layout(id, dimensions, result)?.ty)
    }

    /// Resolve a port for code generation, including padded record strides.
    pub fn resolve_layout(
        &mut self,
        id: TypeId,
        dimensions: &[Dimension],
        result: bool,
    ) -> Converted<CallbackLayout> {
        self.bind(
            |tree, session, dims| {
                // Layout discovery runs before ordinary signal binding. A
                // type reference can refer to a variable declared earlier
                // in this scope (6.23), including in an export prototype.
                let context;
                let dims = if let celox_sv_syntax::DataTypeKind::TypeOf(operand) =
                    tree.declarations().data_type(id).kind
                {
                    context = dimensions::type_reference_context(operand, tree, session, dims)?;
                    &context
                } else {
                    dims
                };
                let native = native_dpi_type(
                    id,
                    tree,
                    session,
                    dims,
                    if result { "result" } else { "argument" },
                )?;
                let mut bounds = dpi_dimensions(dimensions, tree, session, dims)?;
                bounds.extend(native.dimensions);
                let mut ty =
                    InstanceScope::describe(dims, tree, native.element.as_deref(), native.abi)?;
                ty.structure = native.structure;
                ty.unpacked = bounds;
                ty.open_packed = native.open_packed;
                Ok(CallbackLayout {
                    ty,
                    record_arrays: native.record_arrays,
                })
            },
            |left, right| {
                left.ty.same_layout(&right.ty) && left.record_arrays == right.record_arrays
            },
        )
    }
}

impl CallbackType {
    /// Default type of a formal without an explicit or inherited data type.
    pub fn implicit_logic() -> Self {
        Self::scalar(DpiType::Logic)
    }

    fn scalar(abi: DpiType) -> Self {
        Self {
            abi,
            structure: None,
            enumeration: false,
            packed: Vec::new(),
            open_packed: false,
            unpacked: Vec::new(),
            fields: Vec::new(),
            record_name: None,
        }
    }

    // Vector helpers receive a word count per call. Records have a single
    // compiled sizeof and fixed field offsets, including padding and strings.
    fn same_layout(&self, other: &Self) -> bool {
        if self.structure.is_some() || other.structure.is_some() {
            return self == other;
        }
        let same_element = self.abi == other.abi
            || matches!(
                (self.abi, other.abi),
                (DpiType::BitVector { .. }, DpiType::BitVector { .. })
                    | (DpiType::LogicVector { .. }, DpiType::LogicVector { .. })
            );
        same_element
            && self.enumeration == other.enumeration
            && self.open_packed == other.open_packed
            && self
                .unpacked
                .iter()
                .map(Option::is_some)
                .eq(other.unpacked.iter().map(Option::is_some))
    }
}

impl InstanceScope {
    fn describe(
        dims: &PackedDimensions,
        tree: &AnalysisContext<'_>,
        ty: Option<&Type>,
        abi: DpiType,
    ) -> Converted<CallbackType> {
        let bound = |expr| {
            eval_ast_const_expr(&tree.functions, expr, &dims.const_env)
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| unsupported("DPI-C callback array bound"))
        };
        let mut output = CallbackType::scalar(abi);
        let Some(ty) = ty else { return Ok(output) };
        output.enumeration = ty.enumeration().is_some();
        output.packed = packed_bounds(ty, tree, dims)?;
        for range in ty.unpacked_ranges() {
            output
                .unpacked
                .push(Some((bound(range.left())?, bound(range.right())?)));
        }
        if let Some(record) = ty.unpacked_struct() {
            output.record_name = ty.declaration_name().map(str::to_owned);
            for member in record.members() {
                let field = &member.r#type;
                let abi = if let Some(inner) = field.unpacked_struct() {
                    DpiType::BitVector {
                        width: inner.width(),
                        signed: false,
                    }
                } else {
                    let mut width = member.width;
                    for range in field.unpacked_ranges() {
                        width /= bound(range.left())?.abs_diff(bound(range.right())?) as usize + 1;
                    }
                    basic_type(field, width).ok_or_else(|| unsupported("DPI-C field type"))?
                };
                output.fields.push(CallbackField {
                    name: member.name.clone(),
                    ty: Self::describe(dims, tree, Some(field), abi)?,
                });
            }
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(code: &str) -> Converted<CallbackLayout> {
        let scopes = CallbackScopes::parse(&[(code.into(), "callback.sv".into())])?;
        let syntax = scopes.declarations(0);
        let unit = syntax
            .all_units()
            .find(|u| u.name.value() == "Child")
            .unwrap();
        let arg = &syntax.dpi_declaration(unit.dpi_declarations[0]).ports[0];
        scopes
            .scope(0, unit, None)?
            .unwrap()
            .resolve_layout(arg.data_type, &arg.dimensions, false)
    }

    fn argument(code: &str) -> Converted<CallbackType> {
        Ok(layout(code)?.ty)
    }

    #[test]
    fn callback_layout_retains_each_enclosing_record_stride() {
        let layout = layout(
            r#"module Child;
            typedef struct { string words[3:2]; byte tag; } item_t;
            typedef struct { item_t items[4:5][-1:-2]; int n; } row_t;
            typedef struct { row_t rows[8:7]; } packet_t;
            import "DPI-C" context function void edit(inout packet_t data);
        endmodule"#,
        )
        .unwrap();
        let record = layout.ty.structure.as_ref().unwrap();
        assert_eq!(record.fields[0].ty, DpiType::String);
        assert_eq!(record.fields[0].bounds, [(8, 7), (4, 5), (-1, -2), (3, 2)]);
        let strides = &layout.record_arrays[0];
        assert_eq!(
            strides
                .iter()
                .map(|s| (s.rank, s.bytes))
                .collect::<Vec<_>>(),
            [(2, 24), (1, 104)]
        );
        assert_ne!(
            layout
                .ty
                .abi
                .aggregate_layout(&layout.ty.unpacked, Some(record)),
            layout.ty.abi.aggregate_layout_with_records(
                &layout.ty.unpacked,
                Some(record),
                &layout.record_arrays
            )
        );
    }

    #[test]
    fn callback_registration_respects_the_selected_source_root() {
        let sources = [
            (
                r#"package P; import "DPI-C" context function void log_event(); endpackage
                 module Child #(parameter int N = 1);
                    typedef struct { int lanes[N]; } packet_t;
                    import "DPI-C" context function void count(input packet_t p);
                 endmodule"#
                    .to_owned(),
                "leaf.sv".into(),
            ),
            (
                r#"module Left; Child #(1) a(); endmodule
                 module Right; Child #(2) b(); endmodule
                 module Both; Left l(); Right r(); endmodule"#
                    .to_owned(),
                "roots.sv".into(),
            ),
        ];
        for (top, bytes) in [("Left", 4), ("Right", 8)] {
            let scopes = CallbackScopes::parse_for_design(&sources, &[top], &[]).unwrap();
            let labels: Vec<_> = scopes
                .registration_units(1)
                .unwrap()
                .map(|unit| unit.name.value())
                .collect();
            assert_eq!(labels, [top]);
            let mut units = scopes.registration_units(0).unwrap();
            assert_eq!(units.next().unwrap().name.value(), "P");
            let child = units.next().unwrap();
            let arg = &scopes
                .declarations(0)
                .dpi_declaration(child.dpi_declarations[0])
                .ports[0];
            let ty = scopes
                .scope(0, child, None)
                .unwrap()
                .unwrap()
                .resolve_layout(arg.data_type, &arg.dimensions, false)
                .unwrap();
            assert_eq!(ty.ty.structure.unwrap().bytes, bytes);
        }
        let scopes = CallbackScopes::parse_for_design(&sources, &["Left", "Right"], &[]).unwrap();
        assert_eq!(scopes.registration_units(1).unwrap().count(), 2);
        for tops in [&[][..], &["Both"], &["Unknown"], &["Left", "Unknown"]] {
            let scopes = CallbackScopes::parse_for_design(&sources, tops, &[]).unwrap();
            assert_eq!(scopes.registration_units(1).unwrap().count(), 3);
        }
    }

    #[test]
    fn record_layout_uses_each_active_specialization() {
        let code = r#"module Child #(parameter int N = 2);
            typedef struct {int lanes[N];} payload_t;
            import "DPI-C" context function void edit(inout payload_t data);
        endmodule
        module top;
            Child #(.N(1)) first();
            if (0) Child second();
        endmodule"#;
        let shape = argument(code).unwrap();
        assert_eq!(shape.structure.unwrap().bytes, 4);
        assert_eq!(shape.fields[0].ty.unpacked, [Some((0, 0))]);
        let mismatch = code.replace("if (0)", "if (1)");
        let error = argument(&mismatch).unwrap_err().to_string();
        assert!(
            error.contains("incompatible DPI-C callback layouts"),
            "{error}"
        );
    }

    #[test]
    fn nested_callback_layout_sees_each_active_parent() {
        let code = r#"module Owner #(parameter int W = 8);
            typedef bit [W-1:0] word_t;
            typedef struct { word_t word; } payload_t;
            module Child;
                import "DPI-C" context function void inspect(input payload_t data);
            endmodule
        endmodule
        module top;
            Owner #(.W(40)) first();
            if (0) Owner second();
        endmodule"#;
        for code in [
            code.to_owned(),
            code.replacen("endmodule", "endmodule Child named();", 1),
        ] {
            let shape = argument(&code).unwrap();
            assert_eq!(shape.fields[0].ty.packed, [(39, 0)]);
            assert_eq!(shape.structure.unwrap().bytes, 8);
            let error = argument(&code.replace("if (0)", "if (1)"))
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("incompatible DPI-C callback layouts"),
                "{error}"
            );
        }
    }

    #[test]
    fn callback_layout_ignores_a_namesake_in_another_parent() {
        let code = r#"module A;
            module Child #(parameter int W = 8);
                import "DPI-C" context function void inspect(input bit [W-1:0] data);
            endmodule
            Child #(.W(40)) wide();
        endmodule
        module B;
            module Child #(parameter int W = 8);
                bit [W-1:0] unrelated;
            endmodule
            // Optional instance
        endmodule
        module top;
            A a();
            B b();
        endmodule"#;
        for code in [
            code.to_owned(),
            code.replace("// Optional instance", "Child narrow();"),
        ] {
            assert_eq!(argument(&code).unwrap().packed, [(39, 0)]);
        }
    }

    #[test]
    fn callback_bounds_follow_whole_array_overrides() {
        let code = r#"module Child #(parameter int W[1:0]='{1,2});
            typedef struct { int slots[W[0]]; } payload_t;
            import "DPI-C" context function void consume(input payload_t data);
        endmodule
        module top;
            localparam int X[5:4]='{7,15}, Y[5:4]='{3,8};
            Child #(.W(1 ? X : Y)) first();
            if (0) Child #(Y) second();
        endmodule"#;
        assert_eq!(argument(code).unwrap().structure.unwrap().bytes, 60);
        let error = argument(&code.replace("if (0)", "if (1)"))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("incompatible DPI-C callback layouts"),
            "{error}"
        );
    }

    #[test]
    fn callback_bound_merges_ambiguous_array_parameters() {
        let code = r#"module Child;
            typedef int row_t[1:0];
            localparam row_t A = '{8, 7}, B = '{8, 4};
            localparam row_t W = 1'bx ? A : B;
            import "DPI-C" context function void consume(input bit [W[1]+W[0]-1:0] data);
        endmodule"#;
        assert_eq!(argument(code).unwrap().packed, [(7, 0)]);
    }

    #[test]
    fn callback_bound_uses_local_array_parameter_elements() {
        let code = r#"module Child;
            localparam int WIDTHS[2] = '{8, 16};
            import "DPI-C" context function void consume(input bit [WIDTHS[1]-1:0] data);
        endmodule"#;
        assert_eq!(argument(code).unwrap().packed, [(15, 0)]);
    }

    #[test]
    fn task_names_survive_declaration_only_package_analysis() {
        let code = r#"package bridge;
            typedef int number_t;
            import "DPI-C" context task plus_one(inout number_t x);
        endpackage
        module Child;
            import bridge::number_t;
            import bridge::plus_one;
            import "DPI-C" context function int get(input number_t x);
            int n;
            initial plus_one(n);
        endmodule"#;
        assert_eq!(argument(code).unwrap().abi.width(), 32);
        let qualified = code
            .replace("import bridge::plus_one;", "")
            .replace("initial plus_one", "initial bridge::plus_one");
        assert_eq!(argument(&qualified).unwrap().abi.width(), 32);
    }
}
