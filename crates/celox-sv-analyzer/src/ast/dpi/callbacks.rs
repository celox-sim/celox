//! Bind the declarations that native DPI adapters need before elaborating
//! executable bodies. Use the same type binding and ABI as ordinary imports.
use super::*;
use celox_sv_syntax::{BodyItemKind, Declarations, Dimension, DpiKind, TypeId, Unit, UnitKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallbackField {
    pub name: String,
    pub ty: CallbackType,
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

pub struct CallbackScopes {
    trees: Vec<SyntaxTree>,
    packages: packages::Packages,
}

pub struct CallbackScope {
    tree: SyntaxTree,
    session: Session,
    imported: Arc<scope::ScopeSymbols>,
    functions: const_functions::ConstantFunctions,
    dimensions: PackedDimensions,
}

impl CallbackScopes {
    pub fn parse(sources: &[(String, std::path::PathBuf)]) -> Converted<Self> {
        let trees: Vec<_> = sources
            .iter()
            .map(|(text, path)| crate::source_tree::parse_source(text, path))
            .collect::<Result<_, _>>()?;
        let mut needed = HashSet::default();
        let mut units = HashSet::default();
        for tree in &trees {
            for handle in tree.root_scopes()? {
                if let Some(unit) = handle.unit(tree.declarations())
                    && !unit.dpi_declarations.is_empty()
                    && unit.name.spelling != "uvm_pkg"
                {
                    needed
                        .extend(imports::ScopeImports::from_scope(&tree.scoped(handle)?)?.packages);
                    units.insert(tree.compilation_path().to_owned());
                }
            }
        }
        // A package can supply both a type and a task import. The
        // latter has no direct C ABI until the SV wrapper is generated.
        // Bind only the package declarations needed to resolve its types,
        // retaining the original arenas for collecting the wrappers.
        let mut type_trees = trees.clone();
        for tree in &mut type_trees {
            let syntax = tree.declarations();
            let tasks: HashSet<_> = syntax
                .units
                .iter()
                .filter(|u| u.kind == UnitKind::Package)
                .flat_map(|u| u.items.iter().copied())
                .filter(|&item| {
                    matches!(syntax.body_item(item).kind, BodyItemKind::Dpi(id) if {
                        let decl=syntax.dpi_declaration(id);
                        decl.import && decl.kind==DpiKind::Task
                    })
                })
                .collect();
            if !tasks.is_empty() {
                for unit in &mut tree.declarations_mut().units {
                    unit.items.retain(|id| !tasks.contains(id));
                }
            }
        }
        let files: Vec<_> = type_trees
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
        Ok(Self { trees, packages })
    }

    pub fn declarations(&self, file: usize) -> &Declarations {
        self.trees[file].declarations()
    }

    pub fn scope(&self, file: usize, unit: &Unit) -> Converted<CallbackScope> {
        let tree = &self.trees[file];
        let handle = tree
            .root_scopes()?
            .into_iter()
            .find(|h| {
                h.unit(tree.declarations())
                    .is_some_and(|u| u.tokens == unit.tokens)
            })
            .ok_or_else(|| unsupported("nested DPI-C callback scope"))?;
        let tree = tree.scoped(handle)?;
        let imported = Arc::new(imports::imported_symbols(
            &tree,
            &self.packages,
            self.packages.unit(tree.compilation_path()),
        )?);
        let mut session = Session::with_packages(&self.packages, &mut self.packages.design());
        let mut context = AnalysisContext::unspecialized(&tree).importing(imported.clone());
        if unit.kind == UnitKind::Package {
            context.package = Some(unit.name.spelling.as_str().into());
        }
        let aliases = type_aliases_from_scope(&context, &mut session)?;
        // As in module elaboration, parameters can call local and imported
        // functions. Rebind the functions once their parameter values are known.
        let mut constant_types: ConstantTypes =
            imported.constant_types.clone().into_iter().collect();
        context.functions = const_functions::module_constant_functions(
            &context,
            &mut session,
            &imported.const_env,
            &aliases,
            &constant_types,
            &imported.parameter_values,
        );
        context
            .functions
            .extend_missing(&imported.constant_functions);
        let params = parameters_from_scope(
            &context,
            &mut session,
            &aliases,
            &imported.const_env,
            &HashMap::default(),
        )?;
        let mut env = imported.const_env.clone();
        parameters::extend_const_env_with_imported_parameters(
            &context,
            &mut session,
            &mut env,
            &params,
            &imported.parameter_values,
        );
        for param in &params {
            constant_types.remove(param.name());
            if let Some(ty) = &param.semantic_type {
                constant_types.insert(param.name().into(), ty.clone());
            }
        }
        let values = module_elaboration::parameter_value_env_with_imported(
            &context,
            &mut session,
            &params,
            &env,
            &imported,
        );
        context.functions = const_functions::module_constant_functions(
            &context,
            &mut session,
            &env,
            &aliases,
            &constant_types,
            &values,
        );
        context
            .functions
            .extend_missing(&imported.constant_functions);
        let functions = context.functions.clone();
        let aliases = type_aliases_from_scope_with_env(&context, &mut session, &env)?;
        let dimensions = PackedDimensions::new(HashMap::default(), &env, &aliases);
        Ok(CallbackScope {
            tree,
            session,
            imported,
            functions,
            dimensions,
        })
    }
}

impl CallbackScope {
    pub fn resolve(
        &mut self,
        id: TypeId,
        dimensions: &[Dimension],
        result: bool,
    ) -> Converted<CallbackType> {
        let mut tree = AnalysisContext::unspecialized(&self.tree)
            .importing(self.imported.clone())
            .with_functions(self.functions.clone());
        let unit = self.tree.root_unit()?;
        if unit.kind == UnitKind::Package {
            tree.package = Some(unit.name.spelling.as_str().into());
        }
        let native = native_dpi_type(
            id,
            &tree,
            &mut self.session,
            &self.dimensions,
            if result { "result" } else { "argument" },
        )?;
        let mut bounds = dpi_dimensions(dimensions, &tree, &mut self.session, &self.dimensions)?;
        bounds.extend(native.dimensions);
        let mut ty = self.describe(&tree, native.element.as_deref(), native.abi)?;
        ty.structure = native.structure;
        ty.unpacked = bounds;
        ty.open_packed = native.open_packed;
        Ok(ty)
    }

    fn describe(
        &self,
        tree: &AnalysisContext<'_>,
        ty: Option<&Type>,
        abi: DpiType,
    ) -> Converted<CallbackType> {
        let bound = |expr| {
            eval_ast_const_expr(&tree.functions, expr, &self.dimensions.const_env)
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| unsupported("DPI-C callback array bound"))
        };
        let mut output = CallbackType {
            abi,
            structure: None,
            enumeration: false,
            packed: Vec::new(),
            open_packed: false,
            unpacked: Vec::new(),
            fields: Vec::new(),
            record_name: None,
        };
        let Some(ty) = ty else { return Ok(output) };
        output.enumeration = ty.enumeration().is_some();
        output.packed = packed_bounds(ty, tree, &self.dimensions)?;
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
                    ty: self.describe(tree, Some(field), abi)?,
                });
            }
        }
        Ok(output)
    }
}
