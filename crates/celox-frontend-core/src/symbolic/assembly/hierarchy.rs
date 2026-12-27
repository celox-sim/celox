//! The expanded instance hierarchy and the variables of its modules.

use super::*;

/// The instances already bound for direct execution. Module lowering
/// can be retried, but each procedure and its storage keep this identity.
#[derive(Clone)]
pub struct BoundHierarchy {
    pub(super) expanded: HashMap<InstancePath, InstanceId>,
    pub(super) instance_modules: HashMap<InstanceId, ModuleId>,
    pub(super) indexed_instances: HashSet<InstanceId>,
    pub(super) package_instances: HashMap<ModuleId, InstanceId>,
}

impl BoundHierarchy {
    /// Each instance, including the root and packages, has an ID before
    /// the direct plan is published. Paths are only for HDL name resolution.
    pub fn from_plan(
        plan: &crate::direct::Plan,
        instances: &[(InstanceId, ModuleId)],
        packages: &[(ModuleId, InstanceId)],
    ) -> Option<Self> {
        let (root, children) = instances.split_first()?;
        if children.len() != plan.instances.len() {
            return None;
        }
        let root = (root.0, root.1, InstancePath(Vec::new()), false);
        let children = children
            .iter()
            .zip(&plan.instances)
            .map(|(&(id, module), child)| {
                (id, module, InstancePath(child.path.clone()), child.indexed)
            });
        Self::from_instances(std::iter::once(root).chain(children), packages)
    }

    /// Bind each specialized module to the instance assigned by elaboration.
    /// The order in which the compiler visits the modules is immaterial.
    pub fn from_instances(
        instances: impl IntoIterator<Item = (InstanceId, ModuleId, InstancePath, bool)>,
        packages: &[(ModuleId, InstanceId)],
    ) -> Option<Self> {
        let mut expanded = HashMap::default();
        let mut indexed_instances = HashSet::default();
        let mut instance_modules = HashMap::default();
        for (id, module, path, indexed) in instances {
            if expanded.insert(path, id).is_some() || instance_modules.insert(id, module).is_some()
            {
                return None;
            }
            if indexed {
                indexed_instances.insert(id);
            }
        }
        if expanded.get(&InstancePath(Vec::new())) != Some(&InstanceId(0))
            || instance_modules
                .keys()
                .any(|id| id.0 >= instance_modules.len())
            || packages
                .iter()
                .any(|(module, id)| instance_modules.get(id) != Some(module))
        {
            return None;
        }
        let package_instances: HashMap<_, _> = packages.iter().copied().collect();
        if package_instances.len() != packages.len() {
            return None;
        }
        Some(Self {
            expanded,
            instance_modules,
            indexed_instances,
            package_instances,
        })
    }
}

/// A package variable belongs to its package instance, a hierarchical
/// name to its own instance, and a ref port to its bound owner.
pub(super) fn owns_variable(
    module: &SimModule,
    id: SourceVarId,
    kind: crate::VariableKind,
) -> bool {
    !module.package_bindings.contains_key(&id)
        && !module.hierarchical_bindings.contains_key(&id)
        && kind != crate::VariableKind::Ref
}

pub(super) fn module_variables(
    modules: HashMap<ModuleId, SimModule>,
) -> (
    HashMap<ModuleId, HashMap<SourceVarId, VariableInfo>>,
    HashMap<ModuleId, HashMap<Vec<String>, Option<SourceVarId>>>,
) {
    let mut res = HashMap::default();
    let mut path_index = HashMap::default();
    for (id, mut module) in modules {
        let mut variables = HashMap::default();
        let mut paths: HashMap<Vec<String>, Option<SourceVarId>> = HashMap::default();
        for (source_id, variable) in std::mem::take(&mut module.variables) {
            let owned = owns_variable(&module, source_id, variable.kind);
            // A structured ref is an interface member. Its port path
            // names the actual variable without allocating another cell.
            let view = variable.kind == crate::VariableKind::Ref && variable.path.len() > 1;
            if !owned && !view {
                continue;
            }
            // Only module-scope variables are externally addressable. Locals
            // may share the same VarPath, but must not make a legal
            // hierarchical or public lookup appear ambiguous.
            if variable.module_affiliated {
                match paths.entry(variable.path.clone()) {
                    std::collections::hash_map::Entry::Vacant(e) => {
                        e.insert(Some(source_id));
                    }
                    std::collections::hash_map::Entry::Occupied(mut e) => {
                        // Duplicate visible VarPath — mark as ambiguous.
                        e.insert(None);
                    }
                }
            }
            if !owned {
                continue;
            }
            variables.insert(
                source_id,
                VariableInfo {
                    id: source_id,
                    path: variable.path,
                    var_kind: variable.kind,
                    signed: variable.signed,
                    packed_ranges: variable.packed_ranges,
                    packed_dims: variable.packed_dims,
                    unpacked_ranges: variable.unpacked_ranges,
                    metadata: variable.metadata,
                },
            );
        }
        res.insert(id, variables);
        path_index.insert(id, paths);
    }
    (res, path_index)
}

/// The parent of every expanded instance, indexed by instance id, with
/// `usize::MAX` for the root.
pub(super) fn instance_parents(expanded: &HashMap<InstancePath, InstanceId>) -> Vec<usize> {
    let count = expanded
        .values()
        .map(|instance| instance.0 + 1)
        .max()
        .unwrap_or(0);
    let mut parents = vec![usize::MAX; count];
    for (path, instance) in expanded {
        if let Some((_, parent_path)) = path.0.split_last()
            && let Some(parent) = expanded.get(&InstancePath(parent_path.to_vec()))
        {
            parents[instance.0] = parent.0;
        }
    }
    parents
}

pub(super) fn expand_hierarchy(
    top: &ModuleId,
    modules: &HashMap<ModuleId, SimModule>,
) -> (
    HashMap<InstancePath, InstanceId>,
    HashMap<InstanceId, ModuleId>,
    HashSet<InstanceId>,
) {
    let mut expanded = HashMap::default();
    let mut instance_modules = HashMap::default();
    let mut indexed_instances = HashSet::default();
    let mut instance_id = 0;
    let path = vec![];
    let id = InstanceId(instance_id);
    instance_modules.insert(id, *top);
    expanded.insert(InstancePath(path.clone()), id);
    instance_id += 1;
    expand(
        top,
        path,
        modules,
        &mut expanded,
        &mut instance_modules,
        &mut indexed_instances,
        &mut instance_id,
    );
    (expanded, instance_modules, indexed_instances)
}

pub(super) fn expand(
    target: &ModuleId,
    path: Vec<(String, usize)>,
    modules: &HashMap<ModuleId, SimModule>,
    expanded: &mut HashMap<InstancePath, InstanceId>,
    instance_modules: &mut HashMap<InstanceId, ModuleId>,
    indexed_instances: &mut HashSet<InstanceId>,
    instance_id: &mut usize,
) {
    let module = &modules[target];
    // Use the same preorder as direct::Plan::append. In particular two
    // generate iterations with the same display name have distinct IDs.
    module.visit_children(|name, index, child, indexed| {
        let mut path = path.clone();
        path.push((name.to_owned(), index));
        let id = InstanceId(*instance_id);
        expanded.insert(InstancePath(path.clone()), id);
        instance_modules.insert(id, child);
        if indexed {
            indexed_instances.insert(id);
        }
        *instance_id += 1;
        expand(
            &child,
            path,
            modules,
            expanded,
            instance_modules,
            indexed_instances,
            instance_id,
        );
    });
}
