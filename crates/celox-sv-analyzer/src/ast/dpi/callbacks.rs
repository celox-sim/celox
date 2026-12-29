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
    parents: HashMap<String, Vec<(usize, ScopeHandle)>>,
    nested: HashSet<(usize, usize)>,
    implicit: HashMap<(usize, usize), Vec<String>>,
}

impl Hierarchy {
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
    trees: Vec<SyntaxTree>,
    packages: packages::Packages,
}

pub struct CallbackScope {
    instances: Vec<InstanceScope>,
}

struct InstanceScope {
    tree: SyntaxTree,
    session: Session,
    imported: Arc<scope::ScopeSymbols>,
    functions: const_functions::ConstantFunctions,
    dimensions: PackedDimensions,
    generated: Vec<generate::Item>,
}

impl CallbackScopes {
    pub fn parse(sources: &[(String, std::path::PathBuf)]) -> Converted<Self> {
        let mut trees: Vec<_> = sources
            .iter()
            .map(|(text, path)| crate::source_tree::parse_source(text, path))
            .collect::<Result<_, _>>()?;
        crate::source_tree::qualify_nested(&mut trees);
        let mut needed = HashSet::default();
        let mut units = HashSet::default();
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
                }
                // Mirror the implicit instances created by instances_from_scope.
                for &id in &unit.children {
                    let child = syntax.unit(id);
                    if !implicit.contains(&child.tokens.start)
                        || timescales::time_only(child, syntax)
                    {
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
            if generated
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
        Ok(Self {
            trees,
            packages,
            hierarchy,
        })
    }

    pub fn declarations(&self, file: usize) -> &Declarations {
        self.trees[file].declarations()
    }

    /// Source units and nested units that can own callback registrations.
    /// Inserting a registration into an implicit, time-only module would
    /// turn it into an executable module and expose its name globally.
    pub fn registration_units(&self, file: usize) -> Converted<impl Iterator<Item = &Unit>> {
        let syntax = self.declarations(file);
        let time_only = timescales::time_only_modules(syntax)?;
        Ok(syntax
            .all_units()
            .filter(move |unit| !time_only.contains(&unit.tokens.start)))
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

    /// Collect each specialization and each generate iteration in which
    /// this declaration is active, before assigning its C layout.
    pub fn scope(
        &self,
        file: usize,
        unit: &Unit,
        generated: Option<celox_sv_syntax::BodyItemId>,
    ) -> Converted<Option<CallbackScope>> {
        if generated.is_none()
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
            if !self.hierarchy.parents.contains_key(name) {
                pending.push((name, Vec::new(), Vec::new(), None));
            }
        }
        if pending.is_empty() {
            pending.push((target_name, Vec::new(), Vec::new(), None));
        }
        let mut instances = Vec::new();
        let mut seen = HashSet::default();
        while let Some((name, bindings, mut path, enclosing)) = pending.pop() {
            if !seen.insert((name, bindings.clone(), enclosing.clone())) {
                continue;
            }
            // As in frontend specialization, bound parameter-changing
            // recursion along a path, without limiting sibling instances.
            if path.iter().filter(|&&ancestor| ancestor == name).count() >= 64 {
                return Err(unsupported("recursive DPI-C callback specialization"));
            }
            path.push(name);
            let (file, current) = definitions[name];
            let mut caller = self.bind_scope(file, current, bindings, enclosing.as_deref())?;
            let target = name == target_name;
            if target
                && generated.is_none()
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
            let nested = EnclosingScope::children(&tree);
            let outer = (!nested.is_empty())
                .then(|| EnclosingScope::capture(dims))
                .flatten();
            for name in self
                .hierarchy
                .implicit
                .get(&(file, current.tokens.start))
                .into_iter()
                .flatten()
            {
                if let Some(&(source, child)) = definitions.get(name.as_str()) {
                    let enclosing = outer.clone();
                    pending.push((
                        self.trees[source].module_key(child),
                        Vec::new(),
                        path.clone(),
                        enclosing,
                    ));
                }
            }
            for item in items.iter() {
                let BodyItemKind::Instance(id) = tree.declarations().body_item(item.id).kind else {
                    continue;
                };
                let instance = tree.declarations().instantiation(id);
                let Some(&(source, child)) = definitions.get(tree.instantiated_key(instance))
                else {
                    continue;
                };
                let interface = ModuleInterface {
                    parameters: child
                        .overridable_parameters()
                        .map(|p| p.name.spelling.clone())
                        .collect(),
                    ports: Vec::new(),
                };
                let context = item.scoped(&tree);
                let local = item.dimensions(dims);
                let mut bindings = instances::parameter_overrides(
                    instance.parameters.as_deref(),
                    &context,
                    &mut caller.session,
                    Some(&interface),
                    &local,
                    false,
                )?;
                for param in &mut bindings {
                    instances::resolve_override(
                        param,
                        &context,
                        &mut caller.session,
                        &local.const_env,
                        &local,
                    )?;
                }
                // Equal value arguments can still denote different instances
                // when a type argument changes the layout.
                bindings.sort_by(|a, b| a.name.cmp(&b.name));
                let enclosing = outer
                    .clone()
                    .filter(|_| nested.contains(self.trees[source].module_key(child)));
                pending.push((
                    self.trees[source].module_key(child),
                    bindings,
                    path.clone(),
                    enclosing,
                ));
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
