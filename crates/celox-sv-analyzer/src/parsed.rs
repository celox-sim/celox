//! Reusable syntax and module metadata for hierarchy specialization.

pub(crate) mod configuration;
mod configuration_instances;

use std::path::{Path, PathBuf};

use fxhash::FxHashMap as HashMap;

use crate::{AnalyzerError, Design, Ir, ModuleInterfaces, Packages, analyze, ast, ir, source_tree};

/// A parsed source that can analyze many modules or parameter specializations.
///
/// The syntax tree and module interfaces are built once. Module lookup follows
/// cached top-level declaration indices, without scanning unrelated bodies.
/// No elaborated AST is cached: overrides and constant-function environments
/// remain local to each analysis. Parallel lowering workers can share the
/// parsed source through [`std::sync::Arc`].
pub struct ParsedSource {
    code: std::sync::Arc<str>,
    path: PathBuf,
    tree: std::sync::Arc<source_tree::SourceTree>,
    // Only external syntax inspection needs a Vec<Token> for indexed files.
    #[expect(
        clippy::disallowed_types,
        reason = "each parsed source owns its syntax view and parallel lowering workers can request the same immutable tokens"
    )]
    inspection: std::sync::OnceLock<Box<celox_sv_syntax::Declarations>>,
    index: ast::module_index::ModuleIndex,
    /// Immutable declaration diagnostics, indexed once alongside module syntax.
    warnings: HashMap<String, Vec<ir::AnalyzerWarning>>,
    /// The modules whose later declarations were left out
    /// ([`Self::parse_with_first_modules`]).
    duplicate_modules: Vec<String>,
}

/// What a module analysis lowers.
#[derive(Clone, Copy)]
enum ModuleAnalysis<'a> {
    /// The whole module, with the objects its hierarchical names denote,
    /// and its variables and nets that other modules force through theirs.
    Full(ast::ResolvedHierarchy<'a>, ast::HierarchicalAccess<'a>),
    DeclarationsOnly,
}

impl Clone for ParsedSource {
    fn clone(&self) -> Self {
        Self {
            code: self.code.clone(),
            path: self.path.clone(),
            tree: self.tree.clone(),
            inspection: Default::default(),
            index: self.index.clone(),
            warnings: self.warnings.clone(),
            duplicate_modules: self.duplicate_modules.clone(),
        }
    }
}

pub(crate) struct InterfaceSubroutine {
    pub interface: String,
    pub name: String,
    pub formals: Vec<String>,
    pub dpi: bool,
}

impl ParsedSource {
    pub(crate) fn tree(&self) -> &source_tree::SourceTree {
        &self.tree
    }

    pub(crate) fn code(&self) -> &str {
        &self.code
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Parse preprocessed compilation units directly from their token streams,
    /// without re-lexing or re-preprocessing.
    pub fn parse_preprocessed_units(
        units: &[crate::syntax::PreprocessedUnit],
        first_modules: bool,
    ) -> Result<Vec<Self>, AnalyzerError> {
        source_tree::parse_preprocessed_units(units, first_modules)?
            .into_iter()
            .zip(units)
            .map(|((tree, names), unit)| Self::index(tree, names, "", &unit.path))
            .collect()
    }

    /// Implicit-net permissions for the module declarations retained by the
    /// parser. Absence of an entry means the default wire rule applies.
    pub fn implicit_net_permissions(&self) -> Result<Vec<(String, bool)>, AnalyzerError> {
        let tree = self.tree.declarations();
        // Inspect expanded directives. A macro may supply the directive or its
        // value, and a discarded duplicate declaration may have contained one.
        if !tree.directives.iter().any(|range| {
            tree.token_slice()
                .range(range.range())
                .any(|token| token.text == "default_nettype")
        }) {
            return Ok(Vec::new());
        }
        // Token positions distinguish homonyms even in expanded macros.
        let nested: HashMap<_, _> = tree
            .nested_units
            .iter()
            .map(|unit| (unit.header.start, self.tree.module_key(unit)))
            .collect();
        crate::syntax::net_permissions(tree.token_slice(), None, |at, name| {
            nested.get(&at).copied().unwrap_or(name).to_owned()
        })
    }

    /// Bind a standalone scope with fixed integral declarations directly.
    /// The resulting module is for execution only, with no exported symbols.
    #[doc(hidden)]
    pub fn flat_module(
        &self,
        top: &str,
        options: &crate::AnalysisOptions,
    ) -> Option<(ir::Module, celox_design::TimeScale)> {
        if self.tree.declarations().source_items.len() != 1
            || self.tree.declarations().units.len() != 1
            || !self.duplicate_modules.is_empty()
            || self.warnings.get(top).is_some_and(|w| !w.is_empty())
            || !ast::warnings::packages(&self.tree).is_empty()
        {
            return None;
        }
        let (unit, precision) = ast::timescales::standalone(&self.tree, top, options)?;
        let ticks = 10u64.checked_pow((unit - precision).try_into().ok()?)?;
        let scale = celox_design::TimeScale {
            unit: unit.try_into().ok()?,
            precision: precision.try_into().ok()?,
        };
        Some((ir::flat::bind(&self.tree, top, ticks)?, scale))
    }

    /// Parse separate compilation units of one design, resolving module and
    /// interface bind targets after all units have been parsed (23.11).
    pub fn parse_units(
        sources: &[(&str, &Path)],
        first_modules: bool,
    ) -> Result<Vec<Self>, AnalyzerError> {
        source_tree::parse_units(sources, first_modules)?
            .into_iter()
            .zip(sources)
            .map(|((tree, names), (code, path))| Self::index(tree, names, code, path))
            .collect()
    }

    /// A single file for direct execution. Only this private tree may
    /// refer to trivia by the byte spans between its significant tokens.
    #[doc(hidden)]
    pub fn parse_for_execution(
        code: &str,
        path: &Path,
        first_modules: bool,
    ) -> Result<Self, AnalyzerError> {
        let (tree, names) = source_tree::parse_execution(code, path, first_modules)?;
        Self::index(tree, names, code, path)
    }

    pub fn parse(code: &str, path: &Path) -> Result<Self, AnalyzerError> {
        Self::index(
            source_tree::parse_source(code, path)?,
            Vec::new(),
            code,
            path,
        )
    }

    /// [`Self::parse`] for a design that may declare a module more than
    /// once: the first declaration is the module and the others are left out
    /// ([`crate::AnalysisOptions::first_duplicate_module`]). `declared`
    /// holds the modules of the sources parsed before this one, in source
    /// order, and receives the modules of this one.
    pub fn parse_with_first_modules(
        code: &str,
        path: &Path,
        declared: &mut fxhash::FxHashSet<String>,
    ) -> Result<Self, AnalyzerError> {
        let (tree, duplicate_modules) =
            source_tree::parse_source_with_first_modules(code, path, declared)?;
        Self::index(tree, duplicate_modules, code, path)
    }

    fn index(
        tree: source_tree::SourceTree,
        duplicate_modules: Vec<String>,
        code: &str,
        path: &Path,
    ) -> Result<Self, AnalyzerError> {
        let index = ast::module_index::ModuleIndex::from_declarations(&tree, tree.declarations())?;
        let warnings = ast::warnings::components(&tree);
        Ok(Self {
            code: tree
                .declarations()
                .contiguous_text()
                .cloned()
                .unwrap_or_else(|| code.into()),
            path: path.to_path_buf(),
            tree: std::sync::Arc::new(tree),
            inspection: Default::default(),
            index,
            warnings,
            duplicate_modules,
        })
    }

    /// Plan interface port bindings and reflection paths from the same
    /// declarations used for module analysis. Parse the sources in compilation
    /// order with the design's duplicate-module policy before calling this.
    pub fn plan_interfaces_with_member_paths(
        sources: &[&Self],
        bindings: &[(String, String, Vec<(String, String)>)],
    ) -> Result<(crate::NativeInterfacePlan, crate::InterfaceMemberPaths), AnalyzerError> {
        let sources = sources
            .iter()
            .map(|source| (source.code.as_ref(), source.tree.as_ref()))
            .collect::<Vec<_>>();
        ast::interfaces::plan_interfaces_from_trees(&sources, bindings)
    }

    pub fn module_names(&self) -> &[String] {
        self.index.names()
    }

    /// Source span of the last header declaring module `name` in this source.
    pub fn module_header_span(&self, name: &str) -> Option<ir::SourceSpan> {
        let native = self.tree.declarations();
        native
            .all_units()
            .filter(|unit| self.tree.module_key(unit) == name)
            .last()
            .and_then(|unit| ast::source_span_in(unit.header, native))
    }

    /// Estimate independent analysis work from generate loops and body
    /// size. Only inspect direct items, including explicit generate
    /// regions. Even a short loop body can elaborate into many items.
    #[doc(hidden)]
    pub fn module_workload(&self, module: &str) -> (usize, usize) {
        use celox_sv_syntax::BodyItemKind;
        let Some(unit) = self
            .index
            .scopes(module)
            .iter()
            .find_map(|scope| scope.root_unit().ok())
        else {
            return (0, 0);
        };
        let native = self.tree.declarations();
        let loops = unit
            .items
            .iter()
            .map(|&id| match &native.body_item(id).kind {
                BodyItemKind::Loop { .. } => 1,
                BodyItemKind::Region(items) => items
                    .iter()
                    .filter(|&&id| matches!(native.body_item(id).kind, BodyItemKind::Loop { .. }))
                    .count(),
                _ => 0,
            })
            .sum();
        (loops, unit.body.end - unit.body.start)
    }

    /// Native declaration arenas with original token origins. Opaque body forms
    /// retain token ranges and are checked by semantic support boundaries.
    pub fn declarations(&self) -> &celox_sv_syntax::Declarations {
        let syntax = self.tree.declarations();
        if !syntax.tokens.is_empty() || syntax.token_slice().is_empty() {
            return syntax;
        }
        self.inspection.get_or_init(|| {
            let mut owned = Box::new(syntax.clone());
            owned.materialize_tokens();
            owned
        })
    }

    /// The interfaces that virtual interface types of the source name (IEEE
    /// 1800-2023 25.9).
    pub fn virtual_interface_names(&self) -> fxhash::FxHashSet<String> {
        self.tree
            .declarations()
            .type_nodes()
            .filter_map(|(_, data)| match &data.kind {
                celox_sv_syntax::DataTypeKind::VirtualInterface { name, .. } => {
                    Some(ast::instances::normalize_identifier(&name.spelling))
                }
                _ => None,
            })
            .collect()
    }

    /// The tasks, functions and DPI imports each interface declares,
    /// with the names of their formals (13.3, 13.4, 35.5).
    pub(crate) fn interface_subroutine_formals(
        &self,
        interfaces: &fxhash::FxHashSet<String>,
    ) -> Vec<InterfaceSubroutine> {
        let native = self.tree.declarations();
        let mut found = Vec::new();
        for unit in native.all_units() {
            let name = ast::instances::normalize_identifier(&unit.name.spelling);
            if unit.kind != celox_sv_syntax::UnitKind::Interface || !interfaces.contains(&name) {
                continue;
            }
            for item in &unit.items {
                if let celox_sv_syntax::BodyItemKind::Dpi(id) = native.body_item(*item).kind {
                    let dpi = native.dpi_declaration(id);
                    if dpi.import {
                        found.push(InterfaceSubroutine {
                            interface: name.clone(),
                            name: ast::instances::normalize_identifier(&dpi.name.spelling),
                            formals: dpi
                                .ports
                                .iter()
                                .map(|port| {
                                    port.name
                                        .as_ref()
                                        .map(|name| {
                                            ast::instances::normalize_identifier(&name.spelling)
                                        })
                                        .unwrap_or_default()
                                })
                                .collect(),
                            dpi: true,
                        });
                    }
                    continue;
                }
                let celox_sv_syntax::BodyItemKind::Subroutine(id) = native.body_item(*item).kind
                else {
                    continue;
                };
                let subroutine = native.subroutine(id);
                let formals = subroutine
                    .ports
                    .iter()
                    .flatten()
                    .chain(
                        subroutine
                            .port_declarations
                            .iter()
                            .flat_map(|declaration| &declaration.ports),
                    )
                    .filter_map(|port| port.name.as_ref())
                    .map(|name| ast::instances::normalize_identifier(&name.spelling))
                    .collect();
                found.push(InterfaceSubroutine {
                    interface: name.clone(),
                    name: ast::instances::normalize_identifier(&subroutine.name.spelling),
                    formals,
                    dpi: false,
                });
            }
        }
        found
    }

    /// Module, program and interface declarations in the design-element
    /// namespace. Use the same lexical keys as `component_references` (23.4).
    pub fn component_names(&self) -> fxhash::FxHashSet<String> {
        self.tree
            .declarations()
            .all_units()
            .filter(|unit| {
                matches!(
                    unit.kind,
                    celox_sv_syntax::UnitKind::Module
                        | celox_sv_syntax::UnitKind::Program
                        | celox_sv_syntax::UnitKind::Interface
                ) && !unit.external
                    && unit.port_style != celox_sv_syntax::PortStyle::Wildcard
            })
            .map(|unit| self.tree.module_key(unit).to_owned())
            .collect()
    }

    /// Whether a named parameter assignment may name `parameter` on this
    /// module, including a parameter declared in a non-ANSI body (23.10.2.2).
    pub fn has_overridable_module_parameter(&self, module: &str, parameter: &str) -> bool {
        self.index.scopes(module).iter().any(|scope| {
            scope.root_unit().is_ok_and(|unit| {
                unit.overridable_parameters()
                    .any(|p| p.name.value() == parameter)
            })
        })
    }

    /// Value and type parameters that every instance must bind (IEEE 1800-2023 6.20.1).
    pub fn required_module_parameters(&self, module: &str) -> impl Iterator<Item = &str> {
        use celox_sv_syntax::ParameterKind;
        self.index
            .scopes(module)
            .iter()
            .filter_map(|scope| scope.root_unit().ok())
            .flat_map(|unit| unit.parameters.iter().flatten())
            .filter(|parameter| {
                !parameter.local
                    && matches!(
                        parameter.kind,
                        ParameterKind::Type { default: None }
                            | ParameterKind::Value { default: None, .. }
                    )
            })
            .map(|parameter| parameter.name.value())
    }

    pub fn module_interfaces(&self) -> &ModuleInterfaces {
        &self.index.interfaces
    }

    /// Module and interface names referenced by instantiations and ports.
    pub fn component_references(&self) -> fxhash::FxHashSet<String> {
        let mut references = ast::interfaces::body_component_references(&self.tree);
        // A portless nested module or program can be instantiated
        // implicitly (23.4, 24.3). It is not another simulation root.
        let native = self.tree.declarations();
        references.extend(
            native
                .nested_units
                .iter()
                .filter(|child| {
                    child.kind.is_module_like()
                        && !child.external
                        && child.ports.is_empty()
                        && !ast::timescales::time_only(child, native)
                })
                .map(|child| self.tree.module_key(child).to_owned()),
        );
        for unit in self.tree.declarations().all_units() {
            references.extend(
                unit.interface_references(self.tree.declarations())
                    .map(|name| name.spelling.clone()),
            );
        }
        // Spelled as the declarations are named: `\foo ` is `foo`
        // (IEEE 1800-2023 5.6.1).
        references
            .into_iter()
            .map(|name| ast::normalize_identifier(&name))
            .collect()
    }

    /// Analyze the packages declared in `sources`, each once, after the
    /// packages it depends on.
    pub fn analyze_packages(sources: &[&ParsedSource]) -> Result<Packages, AnalyzerError> {
        Self::analyze_packages_with_options(sources, None, crate::AnalysisOptions::default())
    }

    /// Analyze packages and time queries using the roots selected by the
    /// hierarchy elaborator, rather than inferring roots from all sources.
    pub fn analyze_packages_with_roots(
        sources: &[&ParsedSource],
        roots: &[&str],
    ) -> Result<Packages, AnalyzerError> {
        Self::analyze_packages_with_options(sources, Some(roots), crate::AnalysisOptions::default())
    }

    /// Analyze a design with an explicit timescale compatibility policy.
    pub fn analyze_packages_with_options(
        sources: &[&ParsedSource],
        roots: Option<&[&str]>,
        options: crate::AnalysisOptions,
    ) -> Result<Packages, AnalyzerError> {
        Self::analyze_packages_with_plan(sources, roots, options, None)
    }

    /// Analyze package time queries in the hierarchy selected for elaboration.
    pub fn analyze_packages_with_plan(
        sources: &[&ParsedSource],
        roots: Option<&[&str]>,
        options: crate::AnalysisOptions,
        plan: Option<&crate::NativeInterfacePlan>,
    ) -> Result<Packages, AnalyzerError> {
        let trees: Vec<_> = sources
            .iter()
            .map(|source| (source.tree.as_ref(), source.path.as_path()))
            .collect();
        let mut warnings = Vec::new();
        for source in sources {
            ast::warnings::append(&mut warnings, ast::warnings::packages(&source.tree));
            ast::warnings::append(
                &mut warnings,
                source
                    .duplicate_modules
                    .iter()
                    .map(|name| ir::AnalyzerWarning::DuplicateModule { name: name.clone() }),
            );
        }
        let packages = (|| {
            // Module and interface names share a namespace regardless of
            // whether interface ports require a full binding plan. Inspect
            // declarations only, so unrelated interface bodies stay selective.
            let mut design_units = HashMap::default();
            for source in sources {
                for handle in source.tree.root_scopes()? {
                    let Some(unit) = handle.unit(source.tree.declarations()) else {
                        continue;
                    };
                    if !matches!(
                        unit.kind,
                        celox_sv_syntax::UnitKind::Module
                            | celox_sv_syntax::UnitKind::Program
                            | celox_sv_syntax::UnitKind::Interface
                    ) {
                        continue;
                    }
                    let name = source.tree.module_key(unit).to_owned();
                    if let Some(previous) = design_units.insert(name.clone(), unit.kind)
                        && previous != unit.kind
                    {
                        return Err(AnalyzerError::DuplicateModule { name }.with_location(
                            ast::source_span_in(unit.tokens, source.tree.declarations()),
                        ));
                    }
                }
            }
            let mut packages = Packages::analyze_with_options(&trees, roots, options, plan)?;
            packages.interface_names = design_units
                .into_iter()
                .filter_map(|(name, kind)| {
                    (kind == celox_sv_syntax::UnitKind::Interface).then_some(name)
                })
                .collect();
            ast::warnings::append(&mut warnings, packages.warnings().iter().cloned());
            for source in sources {
                for handle in source.tree.root_scopes()? {
                    let Some(unit) = handle.unit(source.tree.declarations()) else {
                        continue;
                    };
                    if unit.kind != celox_sv_syntax::UnitKind::Interface
                        || unit.port_style != celox_sv_syntax::PortStyle::Ansi
                    {
                        continue;
                    }
                    let name = ast::normalize_identifier(&unit.name.spelling);
                    if packages
                        .interface_sources
                        .insert(name.clone(), (source.tree.clone(), source.path.clone()))
                        .is_some()
                    {
                        return Err(AnalyzerError::DuplicateModule { name }.with_location(
                            ast::source_span_in(unit.tokens, source.tree.declarations()),
                        ));
                    }
                }
            }
            if !packages.interface_sources.is_empty()
                && trees.iter().any(|(tree, _)| {
                    tree.declarations().all_units().any(|unit| {
                        unit.ports.iter().any(|port| {
                            port.data_type.is_some_and(|id| {
                                matches!(
                                    tree.declarations().data_type(id).kind,
                                    celox_sv_syntax::DataTypeKind::Interface { .. }
                                ) || (port.direction.is_none() && port.net_type.is_none() && !port.variable && matches!(&tree.declarations().data_type(id).kind,celox_sv_syntax::DataTypeKind::Named(path) if path.len()==1))
                            })
                        })
                    })
                })
            {
                packages.interface_plan = std::sync::Arc::new(
                    Self::plan_interfaces_with_member_paths(sources, &[])?.0,
                );
            }
            packages.build_virtual_interface_calls()?;
            packages.build_design_subroutines();
            packages.check_unreferenced_interfaces(&trees)?;
            if let Some(plan) = plan {
                packages.interface_plan = std::sync::Arc::new(plan.clone());
            }
            Ok(packages)
        })();
        match packages {
            Ok(packages) => Ok(packages.with_warnings(warnings)),
            Err(error) => Err(error.with_warnings(warnings)),
        }
    }

    /// Analyze an instance using its value and caller-resolved type bindings.
    /// Every specialization reuses the original syntax tree.
    pub fn analyze_module(
        &self,
        module_name: &str,
        overrides: &HashMap<String, ir::ConstExpr>,
        type_overrides: &[(String, ast::Type)],
        pattern_overrides: &[(String, ast::BoundPattern)],
        interfaces: &ModuleInterfaces,
        packages: &Packages,
        design: &mut Design,
    ) -> Result<Ir, AnalyzerError> {
        self.analyze_module_with_packages(
            module_name,
            overrides,
            type_overrides,
            pattern_overrides,
            interfaces,
            packages,
            None,
            ModuleAnalysis::Full(
                ast::ResolvedHierarchy::default(),
                ast::HierarchicalAccess::default(),
            ),
            design,
        )
    }

    /// [`Self::analyze_module`] for a module whose hierarchical names
    /// denote `hierarchical`, signals and subroutines of other instances.
    #[allow(clippy::too_many_arguments)]
    pub fn analyze_module_with_hierarchy(
        &self,
        module_name: &str,
        overrides: &HashMap<String, ir::ConstExpr>,
        type_overrides: &[(String, ast::Type)],
        pattern_overrides: &[(String, ast::BoundPattern)],
        interfaces: &ModuleInterfaces,
        packages: &Packages,
        design: &mut Design,
        hierarchical: ast::HierarchicalObjects<'_>,
    ) -> Result<Ir, AnalyzerError> {
        self.analyze_module_with_hierarchy_and_forces(
            module_name,
            overrides,
            type_overrides,
            pattern_overrides,
            interfaces,
            packages,
            design,
            hierarchical,
            &[],
        )
    }

    /// [`Self::analyze_module_with_hierarchy`] for a module whose variables
    /// and nets `forced` other modules force through hierarchical names
    /// (IEEE 1800-2023 10.6.2): the module declares their force controls.
    #[allow(clippy::too_many_arguments)]
    pub fn analyze_module_with_hierarchy_and_forces(
        &self,
        module_name: &str,
        overrides: &HashMap<String, ir::ConstExpr>,
        type_overrides: &[(String, ast::Type)],
        pattern_overrides: &[(String, ast::BoundPattern)],
        interfaces: &ModuleInterfaces,
        packages: &Packages,
        design: &mut Design,
        hierarchical: ast::HierarchicalObjects<'_>,
        forced: &[String],
    ) -> Result<Ir, AnalyzerError> {
        self.analyze_module_with_resolved_hierarchy(
            module_name,
            overrides,
            type_overrides,
            pattern_overrides,
            interfaces,
            packages,
            design,
            ast::ResolvedHierarchy {
                objects: hierarchical,
                forced,
                local_calls: &[],
            },
        )
    }

    /// [`Self::analyze_module_with_hierarchy_and_forces`] including paths
    /// that call functions or tasks of the calling instance itself.
    #[allow(clippy::too_many_arguments)]
    pub fn analyze_module_with_resolved_hierarchy(
        &self,
        module_name: &str,
        overrides: &HashMap<String, ir::ConstExpr>,
        type_overrides: &[(String, ast::Type)],
        pattern_overrides: &[(String, ast::BoundPattern)],
        interfaces: &ModuleInterfaces,
        packages: &Packages,
        design: &mut Design,
        hierarchy: ast::ResolvedHierarchy<'_>,
    ) -> Result<Ir, AnalyzerError> {
        self.analyze_module_with_qualified_hierarchy(
            module_name,
            overrides,
            type_overrides,
            pattern_overrides,
            interfaces,
            packages,
            design,
            hierarchy,
            ast::HierarchicalAccess::default(),
        )
    }

    /// [`Self::analyze_module_with_resolved_hierarchy`] with the names of
    /// imported signals that may be read but not written (6.20.6, 23.6).
    #[allow(clippy::too_many_arguments)]
    pub fn analyze_module_with_qualified_hierarchy(
        &self,
        module_name: &str,
        overrides: &HashMap<String, ir::ConstExpr>,
        type_overrides: &[(String, ast::Type)],
        pattern_overrides: &[(String, ast::BoundPattern)],
        interfaces: &ModuleInterfaces,
        packages: &Packages,
        design: &mut Design,
        hierarchy: ast::ResolvedHierarchy<'_>,
        access: ast::HierarchicalAccess<'_>,
    ) -> Result<Ir, AnalyzerError> {
        self.analyze_module_in_scope(
            module_name,
            overrides,
            type_overrides,
            pattern_overrides,
            interfaces,
            packages,
            design,
            None,
            Some((hierarchy, access)),
        )
    }

    /// The declarations and instances of a specialization, without its
    /// procedures, for elaborating the hierarchy below a module before its
    /// hierarchical names are resolved.
    pub fn analyze_module_hierarchy(
        &self,
        module_name: &str,
        overrides: &HashMap<String, ir::ConstExpr>,
        type_overrides: &[(String, ast::Type)],
        pattern_overrides: &[(String, ast::BoundPattern)],
        interfaces: &ModuleInterfaces,
        packages: &Packages,
        design: &mut Design,
    ) -> Result<Ir, AnalyzerError> {
        self.analyze_module_in_scope(
            module_name,
            overrides,
            type_overrides,
            pattern_overrides,
            interfaces,
            packages,
            design,
            None,
            None,
        )
    }

    /// Analyze a specialization in the scope that contains its declaration.
    /// Pass resolved objects, force targets and access rights for a full
    /// module, or None to elaborate just its declarations and hierarchy.
    #[allow(clippy::too_many_arguments)]
    pub fn analyze_module_in_scope(
        &self,
        module_name: &str,
        overrides: &HashMap<String, ir::ConstExpr>,
        type_overrides: &[(String, ast::Type)],
        pattern_overrides: &[(String, ast::BoundPattern)],
        interfaces: &ModuleInterfaces,
        packages: &Packages,
        design: &mut Design,
        enclosing: Option<&ast::EnclosingScope>,
        body: Option<(ast::ResolvedHierarchy<'_>, ast::HierarchicalAccess<'_>)>,
    ) -> Result<Ir, AnalyzerError> {
        let analysis = match body {
            Some((hierarchy, access)) => ModuleAnalysis::Full(hierarchy, access),
            None => ModuleAnalysis::DeclarationsOnly,
        };
        self.analyze_module_with_packages(
            module_name,
            overrides,
            type_overrides,
            pattern_overrides,
            interfaces,
            packages,
            enclosing,
            analysis,
            design,
        )
    }

    /// The dotted names `a.b.c` written in module `module_name`, the
    /// candidates for hierarchical names (IEEE 1800-2023 23.6), as their
    /// normalized components. A constant decimal index of a component other
    /// than the last stays part of it, as in `u[1]`. Callers decide which
    /// names denote another instance's signal. A specialization of a module
    /// with generic interface ports is scanned in its authored module.
    /// In a nested program a one-component candidate may name a signal of
    /// the enclosing module (24.3).
    pub fn hierarchical_names(&self, module_name: &str, packages: &Packages) -> Vec<Vec<String>> {
        self.scan_hierarchical_names(module_name, packages, false)
    }

    /// The dotted names of [`Self::hierarchical_names`] in which an index
    /// that is no constant decimal, such as a genvar `u[i].x` of a loop
    /// generate construct, is followed by another component: that index is
    /// spelled `[*]`, as in `u[*]`, for the caller to expand over the
    /// elements it may select (IEEE 1800-2023 23.6, 27.4).
    pub fn hierarchical_name_patterns(
        &self,
        module_name: &str,
        packages: &Packages,
    ) -> Vec<Vec<String>> {
        self.scan_hierarchical_names(module_name, packages, true)
            .into_iter()
            .filter(|components| {
                components
                    .iter()
                    .any(|component| component.ends_with("[*]"))
            })
            .collect()
    }

    fn scan_hierarchical_names(
        &self,
        module_name: &str,
        packages: &Packages,
        patterns: bool,
    ) -> Vec<Vec<String>> {
        use celox_sv_syntax::TokenKind;
        let original = packages.authored_module_name(module_name);
        let mut names = Vec::new();
        for scope in self.index.scopes(original) {
            let Ok(unit) = scope.root_unit() else {
                continue;
            };
            if !patterns
                && unit.kind == celox_sv_syntax::UnitKind::Program
                && matches!(scope.scope_handle(), source_tree::ScopeHandle::Unit(_))
            {
                let mut seen = fxhash::FxHashSet::default();
                for expr in &scope.declarations().expressions {
                    if unit.body.start <= expr.tokens.start
                        && expr.tokens.end <= unit.body.end
                        && let celox_sv_syntax::ExprKind::Name(name) = &expr.kind
                    {
                        let name = ast::normalize_identifier(&name.spelling);
                        if seen.insert(name.clone()) {
                            names.push(vec![name]);
                        }
                    }
                }
            }
            let significant: Vec<_> = scope
                .declarations()
                .token_slice()
                .range(unit.tokens.range())
                .filter(|token| !token.is_trivia())
                .collect();
            let is_name = |index: usize| {
                significant.get(index).is_some_and(|token| {
                    matches!(
                        token.kind,
                        TokenKind::Identifier | TokenKind::EscapedIdentifier
                    ) || (token.kind == TokenKind::SystemIdentifier && token.text == "$root")
                })
            };
            let text = |index: usize| significant.get(index).map(|token| token.text);
            for start in 0..significant.len() {
                if !is_name(start)
                    || start
                        .checked_sub(1)
                        .and_then(text)
                        .is_some_and(|previous| previous == "." || previous == "::")
                {
                    continue;
                }
                let mut components = vec![ast::normalize_identifier(significant[start].text)];
                let mut at = start + 1;
                loop {
                    if text(at) == Some("[")
                        && significant
                            .get(at + 1)
                            .is_some_and(|token| token.kind == TokenKind::Number)
                        && text(at + 2) == Some("]")
                        && text(at + 3) == Some(".")
                        && let Ok(index) = text(at + 1).unwrap().replace('_', "").parse::<u64>()
                    {
                        ast::instances::push_hierarchical_index(
                            components.last_mut().unwrap(),
                            index,
                        );
                        at += 3;
                    } else if patterns && text(at) == Some("[") {
                        // Any other index, up to its closing bracket.
                        let mut depth = 0usize;
                        let mut close = None;
                        for index in at..significant.len() {
                            match text(index) {
                                Some("[") => depth += 1,
                                Some("]") => {
                                    depth -= 1;
                                    if depth == 0 {
                                        close = Some(index);
                                        break;
                                    }
                                }
                                Some(";") => break,
                                _ => {}
                            }
                        }
                        if let Some(close) = close
                            && text(close + 1) == Some(".")
                        {
                            ast::instances::push_hierarchical_index(
                                components.last_mut().unwrap(),
                                "*",
                            );
                            at = close + 1;
                        }
                    }
                    if text(at) == Some(".") && is_name(at + 1) {
                        components.push(ast::normalize_identifier(significant[at + 1].text));
                        at += 2;
                    } else {
                        break;
                    }
                }
                if components.len() > 1 && !names.contains(&components) {
                    names.push(components);
                }
            }
        }
        names
    }

    /// The names of the functions and tasks that module `module_name`
    /// declares in its own scope, which hierarchical names of other modules
    /// may call (IEEE 1800-2023 23.8).
    pub fn subroutine_names(&self, module_name: &str, packages: &Packages) -> Vec<String> {
        let original = packages.authored_module_name(module_name);
        let mut names = Vec::new();
        for scope in self.index.scopes(original) {
            for name in ast::subroutine_owners::module_subroutine_names(scope) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    }

    /// Inspect declaration shapes without lowering procedures or tasks.
    /// The returned IR is metadata for tooling, not an executable simulation.
    pub fn analyze_module_declarations(
        &self,
        module_name: &str,
        overrides: &HashMap<String, ir::ConstExpr>,
        packages: &Packages,
        design: &mut Design,
    ) -> Result<Ir, AnalyzerError> {
        self.analyze_module_declarations_with_interfaces(
            module_name,
            overrides,
            &ModuleInterfaces::default(),
            packages,
            design,
        )
    }

    /// Inspect declaration shapes with interfaces of modules in other sources.
    /// This retains the metadata-only contract of `analyze_module_declarations`.
    pub fn analyze_module_declarations_with_interfaces(
        &self,
        module_name: &str,
        overrides: &HashMap<String, ir::ConstExpr>,
        interfaces: &ModuleInterfaces,
        packages: &Packages,
        design: &mut Design,
    ) -> Result<Ir, AnalyzerError> {
        self.validate_module_namespace(module_name, packages)?;
        let overrides = overrides
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let source = ast::Source::from_indexed_syntax_module(
            &self.tree,
            &self.path,
            &self.index,
            module_name,
            ast::ModuleParameterBindings {
                enclosing: None,
                declarations_only: true,
                values: &overrides,
                types: &[],
                patterns: &[],
                hierarchy: ast::ResolvedHierarchy::default(),
                access: ast::HierarchicalAccess::default(),
            },
            interfaces,
            packages,
            design,
        )?;
        analyze::analyze_source_in(source, design)
    }

    /// Analyze without rewriting the source, retaining literal override
    /// types. The module may use the packages this source declares.
    pub fn analyze_module_with_parameter_expr_overrides(
        &self,
        module_name: &str,
        overrides: &HashMap<String, ir::ConstExpr>,
        interfaces: &ModuleInterfaces,
    ) -> Result<Ir, AnalyzerError> {
        let packages = Self::analyze_packages(&[self])?;
        self.analyze_module_with_packages(
            module_name,
            overrides,
            &[],
            &[],
            interfaces,
            &packages,
            None,
            ModuleAnalysis::Full(
                ast::ResolvedHierarchy::default(),
                ast::HierarchicalAccess::default(),
            ),
            &mut packages.design(),
        )
    }

    fn validate_module_namespace(
        &self,
        module_name: &str,
        packages: &Packages,
    ) -> Result<(), AnalyzerError> {
        let name = ast::normalize_identifier(module_name);
        if packages.interface_names.contains(&name)
            && self
                .index
                .names()
                .iter()
                .any(|module| ast::normalize_identifier(module) == name)
        {
            return Err(
                AnalyzerError::DuplicateModule { name }.with_warnings(packages.warnings().to_vec())
            );
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn analyze_module_with_packages(
        &self,
        module_name: &str,
        overrides: &HashMap<String, ir::ConstExpr>,
        type_overrides: &[(String, ast::Type)],
        pattern_overrides: &[(String, ast::BoundPattern)],
        interfaces: &ModuleInterfaces,
        packages: &Packages,
        enclosing: Option<&ast::EnclosingScope>,
        analysis: ModuleAnalysis<'_>,
        design: &mut Design,
    ) -> Result<Ir, AnalyzerError> {
        let overrides: HashMap<_, _> = overrides
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let original = packages.authored_module_name(module_name).to_owned();
        let original = original.as_str();
        let warnings = self.warnings.get(original).cloned().unwrap_or_default();
        let ir = (|| {
            self.validate_module_namespace(original, packages)?;
            if matches!(analysis, ModuleAnalysis::Full(..))
                && let Some(name) = self.required_module_parameters(original).find(|name| {
                    !overrides.contains_key(*name)
                        && !type_overrides.iter().any(|(key, _)| key.as_str() == *name)
                        && !pattern_overrides
                            .iter()
                            .any(|(key, _)| key.as_str() == *name)
                })
            {
                let native = self.tree.declarations();
                let declaration = native
                    .all_units()
                    .find(|unit| self.tree.module_key(unit) == original);
                let span = declaration
                    .and_then(|unit| {
                        unit.parameters
                            .iter()
                            .flatten()
                            .chain(&unit.body_parameters)
                            .find(|param| ast::normalize_identifier(&param.name.spelling) == *name)
                            .map(|param| param.tokens)
                            .or(Some(unit.header))
                    })
                    .and_then(|tokens| ast::source_span_in(tokens, native));
                return Err(AnalyzerError::MissingModuleParameter {
                    module: declaration.map_or_else(
                        || original.to_owned(),
                        |unit| ast::normalize_identifier(&unit.name.spelling),
                    ),
                    name: name.to_owned(),
                }
                .with_location(span));
            }
            let (hierarchy, access) = match analysis {
                ModuleAnalysis::Full(hierarchy, access) => (hierarchy, access),
                ModuleAnalysis::DeclarationsOnly => Default::default(),
            };
            let source = ast::Source::from_indexed_syntax_module(
                &self.tree,
                &self.path,
                &self.index,
                module_name,
                ast::ModuleParameterBindings {
                    enclosing,
                    declarations_only: matches!(analysis, ModuleAnalysis::DeclarationsOnly),
                    values: &overrides,
                    types: type_overrides,
                    patterns: pattern_overrides,
                    hierarchy,
                    access,
                },
                interfaces,
                packages,
                design,
            )?;
            analyze::analyze_source_in(source, design)
        })();
        crate::finish_analysis(ir, warnings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_directives_switch_implicit_nets_in_execution_order() {
        let path = Path::new("nets.sv");
        let code = format!(
            "/*{}*/\n`default_nettype none\nmodule A; endmodule\n`resetall\nmodule B; endmodule\n`default_nettype wire\nmodule C; endmodule\n",
            "x".repeat(35000)
        );
        let fast = ParsedSource::parse_for_execution(&code, path, true).unwrap();
        assert!(fast.declarations().contiguous_text().is_some());
        let full = ParsedSource::parse(&code, path).unwrap();
        let permissions = fast.implicit_net_permissions().unwrap();
        assert!(fast.tree.declarations().tokens.is_empty());
        assert_eq!(permissions, full.implicit_net_permissions().unwrap());
        assert_eq!(
            permissions,
            [
                ("A".to_string(), false),
                ("B".to_string(), true),
                ("C".to_string(), true)
            ]
        );
    }

    #[test]
    fn execution_trivia_keeps_scope_positions_local_to_their_token_stream() {
        let path = Path::new("input.sv");
        let code = format!(
            "/*{}*/ \n`timescale 1ns/1ps\nmodule M; logic [1:0] w; endmodule\n",
            "x".repeat(35000)
        );
        let full = ParsedSource::parse(&code, path).unwrap();
        for first_modules in [true, false] {
            let s = ParsedSource::parse_for_execution(&code, path, first_modules).unwrap();
            assert_ne!(s.tree.source_text(), full.tree.source_text());
            assert!(s.tree.declarations().tokens.is_empty());
            assert!(!s.tree.declarations().token_slice().is_empty());
            assert!(s.inspection.get().is_none());
            let expected =
                celox_sv_syntax::Declarations::parse_for_execution(&code, path, |_| true)
                    .unwrap()
                    .unwrap();
            std::thread::scope(|workers| {
                let other = workers.spawn(|| s.declarations());
                let syntax = s.declarations();
                assert!(std::ptr::eq(syntax, other.join().unwrap()));
                assert_eq!(syntax.tokens, expected.tokens);
            });
            assert!(std::sync::Arc::ptr_eq(
                &s.code,
                s.declarations().contiguous_text().unwrap()
            ));
            assert_eq!(s.module_names(), full.module_names());
            let scale = s.flat_module("M", &Default::default()).unwrap().1;
            assert_eq!(
                (scale.unit.exponent(), scale.precision.exponent()),
                (-9, -12)
            );
        }
    }

    #[test]
    fn execution_filters_macro_duplicates_before_parsing_their_bodies() {
        let code = r#"`define CELL M
module `CELL; endmodule
`line 127 "renamed.sv" 0
(* marker=1 *) module `CELL; broken + ; endmodule : M
module N; `CELL x(); endmodule
module N; also broken + ; endmodule
module M; also broken + ; endmodule
module Z; endmodule
"#;
        let path = Path::new("macros.sv");
        let fast = ParsedSource::parse_for_execution(code, path, true).unwrap();
        let full =
            ParsedSource::parse_with_first_modules(code, path, &mut Default::default()).unwrap();
        assert_eq!(fast.module_names(), ["M", "N", "Z"]);
        assert_eq!(fast.duplicate_modules, ["M", "N"]);
        assert_eq!(fast.declarations().tokens, full.declarations().tokens);
        assert_eq!(fast.tree.source_text(), full.tree.source_text());
        assert!(fast.declarations().contiguous_text().is_none());
        assert!(ParsedSource::parse_for_execution(code, path, false).is_err());
    }

    #[test]
    fn execution_trivia_preserves_filtered_definitions_and_their_diagnostics() {
        let path = Path::new("input.sv");
        let code = format!(
            "module M; /*{}*/ endmodule\nmodule M; bad + ; endmodule\nmodule N; endmodule",
            "x".repeat(35000)
        );
        let fast = ParsedSource::parse_for_execution(&code, path, true).unwrap();
        let full =
            ParsedSource::parse_with_first_modules(&code, path, &mut Default::default()).unwrap();
        assert_eq!(fast.module_names(), ["M", "N"]);
        assert_eq!(fast.duplicate_modules, ["M"]);
        assert_eq!(fast.declarations().tokens, full.declarations().tokens);
        assert_eq!(fast.tree.source_text(), full.tree.source_text());
    }

    #[test]
    fn constant_array_bounds_follow_each_specialization_and_direction() {
        let source = ParsedSource::parse(
            "module M #(parameter int N = 3);
                 wire [3:0] descending [N-1:0];
                 wire [2:5] ascending [1:3];
                 assign descending[32'sd1] = 4'ha;
                 assign ascending[2][3] = 1;
             endmodule",
            Path::new("array_bounds.sv"),
        )
        .unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        for n in [None, Some(4), Some(7)] {
            let mut parameters = HashMap::default();
            if let Some(n) = n {
                parameters.insert("N".into(), ir::ConstExpr::Literal(n.to_string()));
            }
            let ir = source
                .analyze_module(
                    "M",
                    &parameters,
                    &[],
                    &[],
                    &ModuleInterfaces::default(),
                    &packages,
                    &mut packages.design(),
                )
                .unwrap();
            let bounds = |name| {
                let item = ir.modules()[0]
                    .assignments()
                    .iter()
                    .find(|a| a.lhs() == name)
                    .unwrap();
                let ir::LValue::Select { msb, lsb, .. } = item.lhs_value() else {
                    panic!("expected a selection of {name}");
                };
                match (msb, lsb) {
                    (ir::ConstExpr::Literal(a), ir::ConstExpr::Literal(b)) => {
                        Some((a.parse::<i32>().unwrap(), b.parse::<i32>().unwrap()))
                    }
                    _ => None,
                }
            };
            assert_eq!(bounds("ascending"), Some((6, 6)));
            // Keep the unspecialized declaration symbolic for later overrides.
            assert_eq!(bounds("descending"), n.map(|n| (4 * n - 5, 4 * n - 8)));
        }
    }

    /// A name whose index is no constant decimal and that another component
    /// follows is a pattern, its index spelled `[*]`; a constant index stays.
    #[test]
    fn genvar_indexed_names_are_patterns() {
        let code = r#"
            module Top;
                for (genvar i = 0; i < 2; i++) begin : g
                    initial $display("%0d %0d %0d", d.bus[i].addr, d.u[i + 1].v.w, d.m[i]);
                end
                initial $display("%0d", d.bus[1].addr);
            endmodule
        "#;
        let parsed = ParsedSource::parse(code, Path::new("patterns.sv")).unwrap();
        let packages = Packages::default();
        let patterns = parsed.hierarchical_name_patterns("Top", &packages);
        let spell = |names: &[&[&str]]| -> Vec<Vec<String>> {
            names
                .iter()
                .map(|name| name.iter().map(|part| part.to_string()).collect())
                .collect()
        };
        assert_eq!(
            patterns,
            spell(&[&["d", "bus[*]", "addr"], &["d", "u[*]", "v", "w"]])
        );
        let names = parsed.hierarchical_names("Top", &packages);
        assert!(
            names.contains(&spell(&[&["d", "bus[1]", "addr"]])[0]),
            "{names:?}"
        );
        assert!(
            !names.iter().flatten().any(|part| part.contains("[*]")),
            "{names:?}"
        );
    }

    fn type_binding(text: &str) -> ast::Type {
        let code = format!("module Caller; Child #(.T({text})) c(); endmodule");
        let ir = crate::analyze_source(&code, Path::new("caller.sv")).unwrap();
        ir.modules()[0].instances()[0].parameter_overrides()[0]
            .bound_type()
            .unwrap()
            .clone()
    }

    #[test]
    fn named_type_arguments_preserve_use_site_dimensions() {
        let code = r#"
            module Top;
                typedef logic signed [3:0] nibble_t;
                localparam N = 2;
                Child #(.T(nibble_t [N-1:0])) one_dimension();
            endmodule
        "#;
        let ir = crate::analyze_source(code, Path::new("named_type_dimensions.sv")).unwrap();
        let ty = ir.modules()[0].instances()[0].parameter_overrides()[0]
            .bound_type()
            .unwrap();
        assert_eq!(ty.packed_ranges().len(), 2);
        for (range, left) in ty.packed_ranges().iter().zip(["1", "3"]) {
            assert_eq!(range.left(), &ast::ConstExpr::Literal(left.into()));
            assert_eq!(range.right(), &ast::ConstExpr::Literal("0".into()));
        }
        assert!(!ty.is_signed());
    }

    #[test]
    fn specializations_keep_constants_and_function_bindings_independent() {
        let code = r#"
            module A #(parameter N = 2) (output logic [N-1:0] y);
                function automatic int f(); return N; endfunction
                for (genvar i = 0; i < f(); i++) begin : g
                    logic [N-1:0] s;
                    assign s = N;
                end
                assign y = N;
            endmodule
            module B(output logic [7:0] y);
                function automatic int f(); return 7; endfunction
                localparam V = f();
                assign y = V;
            endmodule
        "#;
        let path = Path::new("specializations.sv");
        let source = ParsedSource::parse(code, path).unwrap();
        for n in [2, 5, 1, 2] {
            let overrides =
                HashMap::from_iter([("N".into(), ir::ConstExpr::Literal(n.to_string()))]);
            let actual = source
                .analyze_module_with_parameter_expr_overrides(
                    "A",
                    &overrides,
                    &ModuleInterfaces::default(),
                )
                .unwrap();
            let fresh = crate::analyze_source_with_module_parameter_overrides(
                code,
                path,
                "A",
                &HashMap::from_iter([("N".into(), n)]),
            )
            .unwrap();
            let expected = &fresh.modules()[0];
            let actual = &actual.modules()[0];
            assert_eq!(actual.parameters(), expected.parameters());
            assert_eq!(actual.ports(), expected.ports());
            assert_eq!(actual.signals(), expected.signals());
            assert_eq!(actual.comb_processes(), expected.comb_processes());
            assert_eq!(actual.signals().len(), n as usize);
            let b = source
                .analyze_module_with_parameter_expr_overrides(
                    "B",
                    &HashMap::default(),
                    &ModuleInterfaces::default(),
                )
                .unwrap();
            assert_eq!(b.modules()[0].parameters()[0].resolved_value(), Some(7));
        }
    }

    #[test]
    fn local_interfaces_override_external_ones_and_other_sources_bind_positionally() {
        let source = ParsedSource::parse(
            r#"
            module Child(input logic a); endmodule
            module Top(input logic x);
                Child c(x);
                External #(3) e(x);
            endmodule
        "#,
            Path::new("interfaces.sv"),
        )
        .unwrap();
        let mut interfaces = HashMap::default();
        interfaces.insert(
            "Child".into(),
            crate::ModuleInterface {
                ports: vec!["wrong".into()],
                parameters: Vec::new(),
            },
        );
        interfaces.insert(
            "External".into(),
            crate::ModuleInterface {
                ports: vec!["ext".into()],
                parameters: vec!["N".into()],
            },
        );
        let ir = source
            .analyze_module_with_parameter_expr_overrides("Top", &HashMap::default(), &interfaces)
            .unwrap();
        let instances = ir.modules()[0].instances();
        assert_eq!(instances[0].port_connections()[0].formal(), "a");
        assert_eq!(instances[1].port_connections()[0].formal(), "ext");
        assert_eq!(instances[1].parameter_overrides()[0].name(), "N");
    }

    #[test]
    fn binds_type_parameters_and_resolves_packages() {
        let code = r#"
            package p; localparam V = 3; endpackage
            module Top #(parameter type T = logic [3:0]) (output T y);
                import p::*;
                assign y = V;
            endmodule
        "#;
        let path = Path::new("rewritten.sv");
        let source = ParsedSource::parse(code, path).unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        let types = vec![("T".into(), type_binding("logic [7:0]"))];
        let actual = source
            .analyze_module(
                "Top",
                &HashMap::default(),
                &types,
                &[],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
        let typed = code.replace("logic [3:0]", "logic [7:0]");
        let expected = crate::analyze_source(&typed, path).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(
            actual.modules()[0].ports()[0].r#type().resolved_width(),
            Some(8)
        );
    }

    /// A type parameter bound to `chandle` makes its variables chandles,
    /// although no source of the design names the type (IEEE 1800-2023
    /// 6.14): their uses as integral operands are rejected.
    #[test]
    fn type_parameters_bound_to_chandle_check_chandle_uses() {
        let code = "module Top #(parameter type T = int);
            T x;
            int n;
            initial n = $countones(x);
        endmodule";
        let source = ParsedSource::parse(code, Path::new("chandle-override.sv")).unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        let types = vec![("T".into(), type_binding("chandle"))];
        let error = source
            .analyze_module(
                "Top",
                &HashMap::default(),
                &types,
                &[],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap_err();
        assert!(
            matches!(
                error.source_error(),
                AnalyzerError::IllegalChandleUse { .. }
            ),
            "{error:?}"
        );
    }

    /// A type parameter bound to a queue of chandles makes its elements
    /// chandles, although no source of the design names the type (IEEE
    /// 1800-2023 6.14, 7.10).
    #[test]
    fn type_parameters_bound_to_containers_of_chandles_check_chandle_uses() {
        let caller =
            "module Caller; typedef chandle handles_t[$]; Child #(.T(handles_t)) c(); endmodule";
        let ir = crate::analyze_source(caller, Path::new("caller.sv")).unwrap();
        let handles = ir.modules()[0].instances()[0].parameter_overrides()[0]
            .bound_type()
            .unwrap()
            .clone();
        let code = "module Top #(parameter type T = int);
            T x;
            int n;
            initial n = $countones(x[0]);
        endmodule";
        let source = ParsedSource::parse(code, Path::new("chandle-queue-override.sv")).unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        let error = source
            .analyze_module(
                "Top",
                &HashMap::default(),
                &[("T".into(), handles)],
                &[],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap_err();
        assert!(
            matches!(
                error.source_error(),
                AnalyzerError::IllegalChandleUse { .. }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn type_bindings_preserve_dependent_defaults_and_instance_isolation() {
        let code = r#"
            module Child #(parameter type T = logic [1:0], parameter type U = T)
                (output T first, output U second, output logic [7:0] width);
                typedef U alias_t;
                function automatic alias_t value(); return '1; endfunction
                if ($bits(T) > 4) begin : wide
                    T local_value;
                    assign local_value = '1;
                end
                assign first = value();
                assign second = value();
                assign width = $bits(T);
            endmodule
        "#;
        let source = ParsedSource::parse(code, Path::new("type_bindings.sv")).unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        for width in [8, 4, 8, 2] {
            let bindings = if width == 2 {
                Vec::new()
            } else {
                vec![(
                    "T".into(),
                    type_binding(&format!("logic [{}:0]", width - 1)),
                )]
            };
            let ir = source
                .analyze_module(
                    "Child",
                    &HashMap::default(),
                    &bindings,
                    &[],
                    &ModuleInterfaces::default(),
                    &packages,
                    &mut packages.design(),
                )
                .unwrap();
            let module = &ir.modules()[0];
            assert_eq!(module.ports()[0].r#type().resolved_width(), Some(width));
            assert_eq!(module.ports()[1].r#type().resolved_width(), Some(width));
            if width > 4 {
                let signal = module
                    .signals()
                    .iter()
                    .find(|s| s.name().ends_with("local_value"))
                    .unwrap();
                assert_eq!(signal.r#type().resolved_width(), Some(width));
            }
        }
    }

    #[test]
    fn type_bindings_support_shorthand_and_missing_defaults() {
        let source = ParsedSource::parse(
            "module Child #(type T)(output T y); assign y='1; endmodule",
            Path::new("required_type.sv"),
        )
        .unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        let ir = source
            .analyze_module(
                "Child",
                &HashMap::default(),
                &[("T".into(), type_binding("bit signed [7:0]"))],
                &[],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
        assert_eq!(
            ir.modules()[0].ports()[0].r#type().resolved_width(),
            Some(8)
        );
        assert!(ir.modules()[0].ports()[0].r#type().is_signed());
        assert_eq!(source.module_interfaces()["Child"].parameters, ["T"]);
    }

    #[test]
    fn type_bindings_reject_unknown_local_and_duplicate_parameters() {
        let source = ParsedSource::parse(
            "module Child #(parameter type T = logic, localparam type L = logic, type M = logic, parameter type N = logic)(output T y); parameter type B = logic; assign y='1; endmodule",
            Path::new("invalid_bindings.sv"),
        ).unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        let ty = type_binding("logic [7:0]");
        assert_eq!(source.module_interfaces()["Child"].parameters, ["T", "N"]);
        for bindings in [
            vec![("missing".into(), ty.clone())],
            vec![("L".into(), ty.clone())],
            vec![("M".into(), ty.clone())],
            vec![("B".into(), ty.clone())],
            vec![("T".into(), ty.clone()), ("T".into(), ty.clone())],
        ] {
            assert!(
                source
                    .analyze_module(
                        "Child",
                        &HashMap::default(),
                        &bindings,
                        &[],
                        &ModuleInterfaces::default(),
                        &packages,
                        &mut packages.design()
                    )
                    .is_err()
            );
        }
        let ir = source
            .analyze_module(
                "Child",
                &HashMap::default(),
                &[],
                &[],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
        assert_eq!(
            ir.modules()[0].ports()[0].r#type().resolved_width(),
            Some(1)
        );
    }

    #[test]
    fn nested_scope_orders_child_imports_parent_aliases_and_unit_types() {
        let source = ParsedSource::parse(
            r#"typedef bit [3:0] outer_t;
            package P; typedef bit [8:0] word_t; endpackage
            module Owner;
                typedef bit [39:0] outer_t;
                typedef bit [31:0] word_t;
                module Leaf;
                    import P::word_t;
                    outer_t from_parent;
                    word_t from_import;
                endmodule
                Leaf u();
            endmodule"#,
            Path::new("nested_scope.sv"),
        )
        .unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        let mut design = packages.design();
        let interfaces = source.module_interfaces();
        let owner = source
            .analyze_module_hierarchy(
                "Owner",
                &HashMap::default(),
                &[],
                &[],
                interfaces,
                &packages,
                &mut design,
            )
            .unwrap();
        let scope = owner.modules()[0].instances()[0].enclosing().unwrap();
        let child = source
            .analyze_module_in_scope(
                "Leaf",
                &HashMap::default(),
                &[],
                &[],
                interfaces,
                &packages,
                &mut design,
                Some(scope),
                Some(Default::default()),
            )
            .unwrap();
        let signals = child.modules()[0].signals();
        let width = |name: &str| {
            signals
                .iter()
                .find(|s| s.name() == name)
                .unwrap()
                .r#type()
                .resolved_width()
        };
        assert_eq!(width("from_parent"), Some(40));
        assert_eq!(width("from_import"), Some(9));
    }

    #[test]
    fn nested_module_name_does_not_resolve_outside_its_parent() {
        let files = ParsedSource::parse_units(
            &[
                (
                    "module A; module Leaf; int x; endmodule endmodule",
                    Path::new("a.sv"),
                ),
                ("module B; Leaf outside(); endmodule", Path::new("b.sv")),
            ],
            false,
        )
        .unwrap();
        assert!(files[1].component_references().contains("Leaf"));
        assert!(!files[0].module_names().iter().any(|n| n == "Leaf"));
    }

    #[test]
    fn nested_module_identifiers_are_lexical_across_files() {
        let files = ParsedSource::parse_units(
            &[
                (
                    "module A; module Leaf; int x; endmodule endmodule",
                    Path::new("a.sv"),
                ),
                (
                    "module B; module Leaf; int y; endmodule Leaf u(); endmodule",
                    Path::new("b.sv"),
                ),
                ("module Leaf; int z; endmodule", Path::new("global.sv")),
            ],
            false,
        )
        .unwrap();
        let mut keys = std::collections::BTreeSet::new();
        for (source, parent, instance) in [(&files[0], "A", "Leaf"), (&files[1], "B", "u")] {
            let ir = source
                .analyze_module_with_parameter_expr_overrides(
                    parent,
                    &HashMap::default(),
                    &ModuleInterfaces::default(),
                )
                .unwrap();
            let child = &ir.modules()[0].instances()[0];
            assert_eq!(child.name(), instance);
            let key = child.module_name();
            assert!(source.component_references().contains(key));
            assert!(source.module_names().iter().any(|n| n == key));
            assert!(keys.insert(key.to_owned()));
        }
        assert!(keys.insert(files[2].module_names()[0].clone()));
    }

    #[test]
    fn qualified_nested_module_validates_parameter_overrides() {
        let source = ParsedSource::parse(
            r#"module Owner;
                module Leaf #(parameter int W = 8, localparam int L = W + 1);
                    bit [W-1:0] data;
                endmodule
                Leaf child();
            endmodule
            module Leaf; endmodule"#,
            Path::new("nested-overrides.sv"),
        )
        .unwrap();
        let interfaces = ModuleInterfaces::default();
        let owner = source
            .analyze_module_with_parameter_expr_overrides("Owner", &HashMap::default(), &interfaces)
            .unwrap();
        let key = owner.modules()[0].instances()[0].module_name();
        assert_ne!(key, "Leaf");
        let specialize = |name: &str| {
            let overrides =
                HashMap::from_iter([(name.to_owned(), ir::ConstExpr::Literal("40".into()))]);
            source.analyze_module_with_parameter_expr_overrides(key, &overrides, &interfaces)
        };
        assert!(matches!(
            specialize("WIDTH"),
            Err(AnalyzerError::UnknownParameterOverride { name }) if name == "WIDTH"
        ));
        assert!(matches!(
            specialize("L"),
            Err(AnalyzerError::LocalParameterOverride { name }) if name == "L"
        ));
        let leaf = specialize("W").unwrap();
        assert_eq!(leaf.modules()[0].parameters()[0].resolved_value(), Some(40));
    }

    #[test]
    fn nested_module_instances_exclude_explicit_and_ported_siblings() {
        let source = ParsedSource::parse(
            r#"timeunit 1ns / 1ps;
            module Top;
                module Implicit; int x; endmodule
                module Ported(input int n); endmodule
                module Explicit; int x; endmodule
                module Timing; timeunit 1ns / 1ps; endmodule
                Explicit chosen();
            endmodule"#,
            Path::new("nested.sv"),
        )
        .unwrap();
        let references = source.component_references();
        assert!(references.contains("Implicit"));
        assert!(references.contains("Explicit"));
        assert!(!references.contains("Timing"));
        let ir = source
            .analyze_module_with_parameter_expr_overrides(
                "Top",
                &HashMap::default(),
                &ModuleInterfaces::default(),
            )
            .unwrap();
        let names = ir.modules()[0]
            .instances()
            .iter()
            .map(|i| (i.module_name(), i.name()))
            .collect::<Vec<_>>();
        assert_eq!(names, [("Implicit", "Implicit"), ("Explicit", "chosen")]);
    }

    #[test]
    fn indexed_lookup_preserves_nested_escaped_and_duplicate_modules() {
        let source = ParsedSource::parse(
            r#"
            module Outer;
                module Inner(output logic y); assign y = 1'b1; endmodule
            endmodule
            module \escaped.name (output logic y); assign y = 1'b0; endmodule
            module Duplicate; endmodule
            module Duplicate; endmodule
            module Legacy(y, y); inout y; endmodule
        "#,
            Path::new("index.sv"),
        )
        .unwrap();
        assert_eq!(
            source.module_names(),
            [
                "Outer",
                "Inner",
                "\\escaped.name",
                "Duplicate",
                "Duplicate",
                "Legacy"
            ]
        );
        for name in ["Inner", "\\escaped.name"] {
            let ir = source
                .analyze_module_with_parameter_expr_overrides(
                    name,
                    &HashMap::default(),
                    &ModuleInterfaces::default(),
                )
                .unwrap();
            assert_eq!(ir.modules()[0].name(), name);
        }
        assert!(matches!(
            source.analyze_module_with_parameter_expr_overrides(
                "Duplicate",
                &HashMap::default(),
                &ModuleInterfaces::default(),
            ),
            Err(AnalyzerError::DuplicateModule { .. })
        ));
        assert!(matches!(
            source.analyze_module_with_parameter_expr_overrides(
                "Legacy",
                &HashMap::default(),
                &ModuleInterfaces::default(),
            ),
            Err(AnalyzerError::Unsupported(_))
        ));
        assert!(
            source
                .analyze_module_with_parameter_expr_overrides(
                    "Missing",
                    &HashMap::default(),
                    &ModuleInterfaces::default(),
                )
                .unwrap()
                .modules()
                .is_empty()
        );
    }
}

#[cfg(test)]
mod pattern_override_tests {
    use super::*;

    #[test]
    fn pattern_specialization_preserves_shadowed_local_parameter_declarations() {
        let source = ParsedSource::parse(
            r#"
                module Top #(parameter byte Q [2] = '{1, 2})(output int y);
                    always_comb begin
                        localparam int Q = 9;
                        y = Q;
                    end
                endmodule
            "#,
            Path::new("pattern_scope.sv"),
        )
        .unwrap();
        let caller = crate::analyze_source(
            "module Caller; Top #(.Q('{-3, -5})) t(); endmodule",
            Path::new("caller.sv"),
        )
        .unwrap();
        let bound = caller.modules()[0].instances()[0].parameter_overrides()[0]
            .bound_pattern()
            .unwrap()
            .clone();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        let ir = source
            .analyze_module(
                "Top",
                &HashMap::default(),
                &[],
                &[("Q".into(), bound)],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
        assert_eq!(ir.modules()[0].initial_processes().len(), 1);
        assert_eq!(
            ir.modules()[0].signals()[0].r#type().resolved_width(),
            Some(16)
        );
    }

    #[test]
    fn pattern_override_leaves_counts_and_keys_use_the_callers_scope() {
        let ir = crate::analyze_source(
            r#"
                module Child #(parameter int N = 1, parameter byte Q [2] = '{1, 2});
                endmodule
                module Top #(parameter int N = 2);
                    Child #(.Q('{N{-N}})) repeated_values();
                    Child #(.Q('{N-2: -N, default: N+1})) keyed_values();
                endmodule
            "#,
            Path::new("pattern_caller.sv"),
        )
        .unwrap();
        let top = ir
            .modules()
            .iter()
            .find(|module| module.name() == "Top")
            .unwrap();
        for instance in top.instances() {
            let pattern = instance.parameter_overrides()[0].bound_pattern().unwrap();
            let child = ParsedSource::parse(
                "module Child #(parameter int N = 1, parameter byte Q [2] = '{1, 2}); endmodule",
                Path::new("child.sv"),
            )
            .unwrap();
            let packages = ParsedSource::analyze_packages(&[&child]).unwrap();
            child
                .analyze_module(
                    "Child",
                    &HashMap::default(),
                    &[],
                    &[("Q".into(), pattern.clone())],
                    &ModuleInterfaces::default(),
                    &packages,
                    &mut packages.design(),
                )
                .unwrap();
        }
    }
}

#[cfg(test)]
mod native_interface_tests {
    use super::*;

    #[test]
    fn escaped_interface_handles_do_not_match_type_keywords() {
        let source = ParsedSource::parse(
            "interface I;logic d;endinterface module Child(I p);endmodule module Top;logic ordinary;if(1)begin:g I \\logic ();Child u(.p(\\logic ));end endmodule",
            Path::new("native-keyword-interface-handle.sv"),
        ).unwrap();
        source
            .analyze_module_with_parameter_expr_overrides(
                "Top",
                &HashMap::default(),
                &ModuleInterfaces::default(),
            )
            .unwrap();
    }

    #[test]
    fn escaped_interface_names_keep_native_binding_identity() {
        let source = ParsedSource::parse(
            "interface \\Bus.Name ;logic d;endinterface module Top;\\Bus.Name h();endmodule",
            Path::new("native-escaped-interface.sv"),
        )
        .unwrap();
        let ir = source
            .analyze_module_with_parameter_expr_overrides(
                "Top",
                &HashMap::default(),
                &ModuleInterfaces::default(),
            )
            .unwrap();
        assert!(ir.modules()[0].instances().is_empty());
        assert_eq!(ir.modules()[0].signals()[0].name(), "h$d");
    }

    #[test]
    fn binds_generated_interface_instances_in_their_own_scopes() {
        let source = ParsedSource::parse(
            r#"
            interface Bus #(parameter W = 4);
                timeunit 1ns / 1ps;
                logic [W-1:0] value;
            endinterface
            module Child(Bus bus);
                timeunit 1us / 1ns;
                logic [7:0] copy;
                assign copy = bus.value;
            endmodule
            module Top(output int u);
                timeunit 1us / 1ns;
                for (genvar i=0; i<2; i++) begin : g
                    Bus #(.W(i+3)) local_info();
                    assign local_info.value = i;
                    Child child(.bus(local_info));
                end
                if (1) begin : h
                    Bus local_info();
                    assign local_info.value = 1;
                    assign u = $timeunit(local_info);
                end
            endmodule
            "#,
            Path::new("native_generated_interface.sv"),
        )
        .unwrap();
        let ir = source
            .analyze_module_with_parameter_expr_overrides(
                "Top",
                &HashMap::default(),
                &ModuleInterfaces::default(),
            )
            .unwrap();
        let top = &ir.modules()[0];
        assert_eq!(top.instances().len(), 2);
        for (index, instance) in top.instances().iter().enumerate() {
            assert_eq!(
                instance.port_connections()[0].actual_expr(),
                Some(&ir::Expr::Ident(format!("g[{index}].local_info$value")))
            );
        }
        for (name, width) in [
            ("g[0].local_info$value", 3),
            ("g[1].local_info$value", 4),
            ("h.local_info$value", 4),
        ] {
            assert_eq!(
                top.signals()
                    .iter()
                    .find(|signal| signal.name() == name)
                    .unwrap()
                    .r#type()
                    .resolved_width(),
                Some(width)
            );
        }
        let before = top.clone();
        assert_eq!(top.assignments().len(), 4);
        assert_eq!(top, &before);
        assert_eq!(top.assignments(), before.assignments());
    }

    #[test]
    fn resolves_interface_parameters_in_array_and_select_bounds() {
        let source = ParsedSource::parse(
            r#"
            interface Cfg #(parameter N = 3); endinterface
            interface Lane; logic [3:0] data; endinterface
            module Top(input logic [7:0] a, output logic [3:0] y);
                Cfg cfg();
                Lane rows[cfg.N]();
                assign y = a[cfg.N:0];
            endmodule
            "#,
            Path::new("native_interface_bounds.sv"),
        )
        .unwrap();
        let ir = source
            .analyze_module_with_parameter_expr_overrides(
                "Top",
                &HashMap::default(),
                &ModuleInterfaces::default(),
            )
            .unwrap();
        let top = &ir.modules()[0];
        assert_eq!(top.signals().len(), 3);
        assert_eq!(top.signals()[2].name(), "rows[2]$data");
        assert_eq!(top.assignments().len(), 1);
    }

    #[test]
    fn keeps_interface_timescales_and_instance_names_in_original_syntax() {
        let source = ParsedSource::parse(
            r#"
            `define UNIT $timeunit()
            interface ClockInfo;
                timeunit 100ps / 10fs;
                localparam U = `UNIT;
                initial $printtimescale;
            endinterface
            module Top;
                timeunit 1ms / 1us;
                ClockInfo info[1:2]();
                localparam U = `UNIT;
            endmodule
            "#,
            Path::new("native_interface_timescales.sv"),
        )
        .unwrap();
        let ir = source
            .analyze_module_with_parameter_expr_overrides(
                "Top",
                &HashMap::default(),
                &ModuleInterfaces::default(),
            )
            .unwrap();
        let top = &ir.modules()[0];
        assert_eq!(
            top.parameters()
                .iter()
                .find(|p| p.name() == "U")
                .unwrap()
                .resolved_value(),
            Some(-3)
        );
        let messages = top
            .initial_processes()
            .iter()
            .flat_map(|process| process.body())
            .filter_map(|statement| {
                if let ir::Stmt::SystemTask { args, home, .. } = statement
                    && let Some(ir::SystemTaskArg::Str(message)) = args.first()
                {
                    Some((message.as_str(), home.clone()))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        // The task names the instance it runs in by its site, which `%m`
        // names (see `interface_binding::bind_instances`).
        let instance = |name: &str| {
            Some(celox_design::SiteHome::Path {
                up: Some(0),
                down: Vec::new(),
                within: Some(name.to_owned()),
            })
        };
        assert_eq!(
            messages,
            [
                ("Time scale of (%m) is 100ps / 10fs", instance("info[1]")),
                ("Time scale of (%m) is 100ps / 10fs", instance("info[2]")),
            ]
        );
    }

    #[test]
    fn binds_generic_child_interfaces_without_cloning_source() {
        let source = ParsedSource::parse(
            r#"
            interface Bus #(parameter W = 4);
                logic [W-1:0] request, response;
            endinterface
            module Child(interface bus);
                assign bus.response = bus.request + 1;
            endmodule
            module Top(input logic [7:0] a, output logic [7:0] y);
                Bus #(.W(8)) bus();
                Child child(.bus(bus));
                assign bus.request = a;
                assign y = bus.response;
            endmodule
        "#,
            Path::new("generic.sv"),
        )
        .unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        let ir = source
            .analyze_module(
                "Top",
                &HashMap::default(),
                &[],
                &[],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
        let instance = &ir.modules()[0].instances()[0];
        assert_eq!(instance.port_connections().len(), 2);
        let overrides = instance
            .parameter_overrides()
            .iter()
            .map(|parameter| {
                (
                    parameter.name().to_string(),
                    parameter.value().unwrap().clone(),
                )
            })
            .collect();
        let child = source
            .analyze_module(
                instance.module_name(),
                &overrides,
                &[],
                &[],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
        assert_eq!(child.modules()[0].name(), instance.module_name());
        assert_eq!(child.modules()[0].ports().len(), 2);
        assert!(
            child.modules()[0]
                .ports()
                .iter()
                .all(|port| port.r#type().resolved_width() == Some(8))
        );
    }

    #[test]
    fn binds_modport_members_and_parameter_widths_without_source_elaboration() {
        let source = ParsedSource::parse(
            r#"
            interface Bus #(parameter W = 4);
                logic [W-1:0] request, response;
                wire ready;
                modport slave(input request, output response, input ready);
            endinterface
            module Child(Bus.slave bus);
                assign bus.response = bus.request + bus.ready;
            endmodule
        "#,
            Path::new("modport.sv"),
        )
        .unwrap();
        let overrides =
            HashMap::from_iter([("bus$W".to_string(), ir::ConstExpr::Literal("8".to_string()))]);
        let ir = source
            .analyze_module_with_parameter_expr_overrides(
                "Child",
                &overrides,
                &ModuleInterfaces::default(),
            )
            .unwrap();
        let module = &ir.modules()[0];
        assert_eq!(module.ports().len(), 3);
        assert!(module.signals().is_empty());
        assert_eq!(module.ports()[0].name(), "bus$request");
        assert_eq!(module.ports()[0].r#type().resolved_width(), Some(8));
        assert_eq!(module.ports()[0].direction(), ir::PortDirection::Ref);
        assert!(module.ports()[0].is_const());
        assert_eq!(module.ports()[1].direction(), ir::PortDirection::Output);
        assert_eq!(module.ports()[2].name(), "bus$ready");
        assert_eq!(module.ports()[2].direction(), ir::PortDirection::Input);
        assert!(module.ports()[2].is_net());
    }

    #[test]
    fn binds_interface_processes_from_another_compilation_unit() {
        let bus = ParsedSource::parse(
            r#"
            interface Bus #(parameter W = 4)(input logic clk);
                logic [W-1:0] request, response;
                initial response = 1;
                always_ff @(posedge clk) response <= request + 1;
            endinterface
        "#,
            Path::new("bus.sv"),
        )
        .unwrap();
        let top = ParsedSource::parse(
            r#"
            module Top(input logic clk, input logic [7:0] a, output logic [7:0] y);
                Bus #(.W(8)) bus(.clk(clk));
                assign bus.request = a;
                assign y = bus.response;
            endmodule
        "#,
            Path::new("top.sv"),
        )
        .unwrap();
        let packages = ParsedSource::analyze_packages(&[&bus, &top]).unwrap();
        let ir = top
            .analyze_module(
                "Top",
                &HashMap::default(),
                &[],
                &[],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
        let module = &ir.modules()[0];
        assert!(module.instances().is_empty());
        assert_eq!(module.ff_processes().len(), 1);
        assert_eq!(module.ff_processes()[0].events()[0].signal(), "bus$clk");
        assert_eq!(module.initial_processes().len(), 1);
        assert_eq!(module.comb_processes().len(), 3);
    }

    #[test]
    fn binds_interface_instances_without_source_elaboration() {
        let source = ParsedSource::parse(
            r#"
            interface Bus #(parameter W = 4);
                logic [W-1:0] request, response;
                assign response = request + 1;
            endinterface
            module Top #(parameter N = 8)(input logic [N-1:0] a, output logic [N-1:0] y);
                Bus #(.W(N)) bus();
                assign bus.request = a;
                assign y = bus.response;
            endmodule
        "#,
            Path::new("native_interface.sv"),
        )
        .unwrap();
        let ir = source
            .analyze_module_with_parameter_expr_overrides(
                "Top",
                &HashMap::default(),
                &ModuleInterfaces::default(),
            )
            .unwrap();
        let top = &ir.modules()[0];
        assert!(top.instances().is_empty());
        assert_eq!(
            top.signals()
                .iter()
                .find(|signal| signal.name() == "bus$request")
                .unwrap()
                .r#type()
                .resolved_width(),
            Some(8)
        );
        assert_eq!(top.comb_processes().len(), 3);
    }
}

#[cfg(test)]
mod declaration_tests {
    use super::*;

    #[test]
    fn native_headers_supply_metadata_and_original_type_syntax() {
        let code = "`define WIDTH 7\ninterface Bus; endinterface module M #(parameter type T=logic[`WIDTH:0],localparam type L=int,type K=int,parameter N=2)(input T a,b,Bus.master bus); parameter BODY=3; endmodule";
        let source = ParsedSource::parse(code, Path::new("native_headers.sv")).unwrap();
        let interface = &source.module_interfaces()["M"];
        assert_eq!(interface.ports, ["a", "b", "bus"]);
        assert_eq!(interface.parameters, ["T", "N"]);
        assert_eq!(
            source.component_names(),
            fxhash::FxHashSet::from_iter(["M".into(), "Bus".into()])
        );
        assert!(source.component_references().contains("Bus"));
        let unit = source
            .declarations()
            .all_units()
            .find(|unit| unit.name.value() == "M")
            .unwrap();
        let celox_sv_syntax::ParameterKind::Type {
            default: Some(data_type),
        } = &unit.parameters.as_ref().unwrap()[0].kind
        else {
            panic!()
        };
        let tokens = &source.declarations().tokens
            [source.declarations().data_type(*data_type).tokens.range()];
        assert!(
            tokens
                .iter()
                .any(|token| token.text == "7" && token.origin.expansion.is_some())
        );
        assert!(unit.body_parameters[0].local);
    }

    #[test]
    fn native_header_success_does_not_accept_a_malformed_body() {
        let code = "module M #(parameter int N=1)(input logic a); and g(a,,a); endmodule";
        assert!(celox_sv_syntax::Declarations::parse(code, Path::new("invalid_body.sv")).is_err());
        assert!(matches!(
            ParsedSource::parse(code, Path::new("invalid_body.sv"))
                .as_ref()
                .map_err(AnalyzerError::source_error),
            Err(AnalyzerError::Parse(_))
        ));
        assert!(source_tree::parse_source(code, Path::new("invalid_body.sv")).is_err());
    }

    #[test]
    fn body_type_parameter_metadata_preserves_the_existing_binding_contract() {
        let source = ParsedSource::parse(
            "module M; parameter type T=logic; parameter int N=3; endmodule",
            Path::new("body_types.sv"),
        )
        .unwrap();
        assert_eq!(source.module_interfaces()["M"].parameters, ["N"]);
        assert_eq!(
            source.declarations().units[0]
                .overridable_parameters()
                .map(|parameter| parameter.name.value())
                .collect::<Vec<_>>(),
            ["T", "N"]
        );
    }

    #[test]
    fn inspects_timed_module_shapes_without_editing_procedure_tokens() {
        let source = ParsedSource::parse(
            r#"
            module Top #(parameter W = 3)(input logic [2*W-1:0] a, output logic [W-1:0] y);
                logic [W-1:0] memory[2];
                wire unused;
                task automatic delayed(); #2 y = a; endtask
                initial forever begin #1; delayed(); end
                final $display("done");
            endmodule
            "#,
            Path::new("timed_declarations.sv"),
        )
        .unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        let overrides =
            HashMap::from_iter([("W".to_string(), ir::ConstExpr::Literal("9".to_string()))]);
        assert!(
            source
                .analyze_module(
                    "Top",
                    &overrides,
                    &[],
                    &[],
                    &ModuleInterfaces::default(),
                    &packages,
                    &mut packages.design()
                )
                .is_ok()
        );
        let ir = source
            .analyze_module_declarations("Top", &overrides, &packages, &mut packages.design())
            .unwrap();
        let module = &ir.modules()[0];
        assert_eq!(module.ports()[0].r#type().resolved_width(), Some(18));
        assert_eq!(module.ports()[1].r#type().resolved_width(), Some(9));
        assert_eq!(
            module
                .signals()
                .iter()
                .find(|s| s.name() == "memory")
                .unwrap()
                .r#type()
                .resolved_width(),
            Some(18)
        );
        assert!(module.initial_processes().is_empty());
        assert!(module.ff_processes().is_empty());
        assert!(module.comb_processes().is_empty());
    }

    #[test]
    fn inspects_interfaces_with_timed_processes_from_original_declarations() {
        let source = ParsedSource::parse(
            r#"
            interface Bus #(parameter W = 4);
                logic [W-1:0] value;
                initial forever #1 value = value + 1;
            endinterface
            module Top(output logic [7:0] y);
                Bus #(.W(8)) bus();
                assign y = bus.value;
            endmodule
            "#,
            Path::new("timed_interface_declarations.sv"),
        )
        .unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        let ir = source
            .analyze_module_declarations(
                "Top",
                &HashMap::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
        let module = &ir.modules()[0];
        assert_eq!(module.ports()[0].r#type().resolved_width(), Some(8));
        assert_eq!(
            module
                .signals()
                .iter()
                .find(|s| s.name() == "bus$value")
                .unwrap()
                .r#type()
                .resolved_width(),
            Some(8)
        );
        assert!(module.initial_processes().is_empty());
    }
}

#[cfg(test)]
mod shared_namespace_tests {
    use super::*;

    #[test]
    fn a_nested_program_and_module_can_share_a_spelling_in_different_parents() {
        let sources = ParsedSource::parse_units(
            &[
                (
                    "module A; module Worker; int x; endmodule Worker m(); endmodule",
                    Path::new("module.sv"),
                ),
                (
                    "module B; program Worker; int y; endprogram Worker p(); endmodule",
                    Path::new("program.sv"),
                ),
            ],
            false,
        )
        .unwrap();
        ParsedSource::analyze_packages(&[&sources[0], &sources[1]]).unwrap();
        for (source, parent) in sources.iter().zip(["A", "B"]) {
            let names = source.component_names();
            let references = source.component_references();
            let key = references.iter().next().unwrap();
            assert_eq!(references.len(), 1);
            assert_ne!(key, "Worker");
            assert_eq!(
                names,
                fxhash::FxHashSet::from_iter([parent.into(), key.clone()])
            );
            assert!(source.module_header_span(key).is_some());
        }
    }

    #[test]
    fn a_missing_nested_parameter_reports_the_authored_name_and_span() {
        let source = ParsedSource::parse(
            "module Leaf; endmodule
             module Parent;
                module Leaf #(parameter int W); endmodule
                Leaf u();
             endmodule",
            Path::new("missing.sv"),
        )
        .unwrap();
        let references = source.component_references();
        let key = references.iter().next().unwrap();
        assert_eq!(source.module_header_span(key).unwrap().line, 3);
        let error = source
            .analyze_module_with_parameter_expr_overrides(
                key,
                &HashMap::default(),
                &ModuleInterfaces::default(),
            )
            .expect_err("missing override");
        assert!(matches!(
            error.source_error(),
            AnalyzerError::MissingModuleParameter { module, name } if module == "Leaf" && name == "W"
        ));
        assert_eq!(error.location().unwrap().line, 3);
    }

    #[test]
    fn rejects_module_interface_name_collisions_without_interface_ports() {
        for (first, second) in [
            ("interface I; endinterface", "module I; endmodule"),
            ("module I; endmodule", "interface I; endinterface"),
            (
                "interface I; endinterface",
                "module I(y); output y; endmodule",
            ),
        ] {
            for split in [false, true] {
                let text = format!(
                    "{first} {} module Top; I i(); endmodule",
                    if split { "" } else { second }
                );
                let a = ParsedSource::parse(&text, Path::new("namespace-a.sv")).unwrap();
                let b = ParsedSource::parse(second, Path::new("namespace-b.sv")).unwrap();
                let sources = if split { vec![&a, &b] } else { vec![&a] };
                assert!(
                    matches!(ParsedSource::analyze_packages(&sources)
                        .as_ref()
                        .map_err(AnalyzerError::source_error),
                    Err(AnalyzerError::DuplicateModule { name }) if name == "I"),
                    "accepted conflicting design-unit names: {first}; {second}; split={split}"
                );
            }
        }
    }

    #[test]
    fn namespace_collision_preserves_package_warnings() {
        for function in [
            "package P; function int f(); $exit; return 0; endfunction endpackage",
            "function int f(); $exit; return 0; endfunction",
        ] {
            let source = ParsedSource::parse(
                &format!("{function} interface I; endinterface module I; endmodule"),
                Path::new("namespace-warnings.sv"),
            )
            .unwrap();
            let error = ParsedSource::analyze_packages(&[&source]).unwrap_err();
            assert!(error.to_string().contains("I"));
            assert_eq!(error.warnings().len(), 1, "{error:?}");
        }
    }

    #[test]
    fn rejects_module_collision_with_prebuilt_interface_packages() {
        for interface in [
            "interface I; endinterface",
            "interface I(a); input a; endinterface",
        ] {
            let source = ParsedSource::parse(interface, Path::new("interface.sv")).unwrap();
            let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
            for module in ["module I; endmodule", "module I(y); output y; endmodule"] {
                let error = crate::analyze_source_module_with_packages(
                    module,
                    Path::new("module.sv"),
                    "I",
                    &HashMap::default(),
                    &packages,
                    &mut packages.design(),
                )
                .unwrap_err();
                assert!(matches!(error, AnalyzerError::DuplicateModule { name } if name == "I"));
                let parsed = ParsedSource::parse(module, Path::new("module.sv")).unwrap();
                assert!(
                    matches!(parsed.analyze_module_declarations("I", &HashMap::default(), &packages, &mut packages.design()),
                Err(AnalyzerError::DuplicateModule { name }) if name == "I")
                );
            }
            // Namespace metadata must not eagerly analyze the non-ANSI body.
            crate::analyze_source_module_with_packages(
                "module Top; endmodule",
                Path::new("top.sv"),
                "Top",
                &HashMap::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
        }
    }

    #[test]
    fn namespace_validation_does_not_analyze_unused_interface_semantics() {
        let source = ParsedSource::parse(
            "interface Unused; real unsupported_value; endinterface module Top(output logic y); assign y = 1; endmodule",
            Path::new("unused-interface.sv"),
        ).unwrap();
        let packages = ParsedSource::analyze_packages(&[&source]).unwrap();
        source
            .analyze_module(
                "Top",
                &HashMap::default(),
                &[],
                &[],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
    }
}
