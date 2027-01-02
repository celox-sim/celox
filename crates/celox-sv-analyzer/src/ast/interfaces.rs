//! Interface contracts and binding plans collected from authored declarations.
//!
//! Port directions and generic bindings are computed before semantic lowering.
//! `interface_binding` binds bodies and references in the original syntax tree;
//! these contracts never generate or reparse SystemVerilog source.

use std::path::Path;

use super::instances::normalize_identifier;
use super::*;
use celox_sv_syntax as native;
type BodyId = native::BodyItemId;
type ExprId = native::ExprId;
type ScopeHandle = crate::source_tree::ScopeHandle;

/// Joins an interface handle (instance or port) and an interface item name.
const SEPARATOR: &str = "$";

/// Interface declarations exported for mixed-language type resolution. The
/// signature uses the original syntax tree, including typedefs and parameter widths.
#[derive(Clone, Debug)]
pub struct InterfacePrototype {
    pub name: String,
    pub module: crate::ir::Module,
    pub time_declarations: String,
    pub modports: std::collections::BTreeMap<String, Vec<(String, String)>>,
    pub parameters: Vec<String>,
    pub driven: Vec<String>,
    pub has_behavior: bool,
    /// A declaration cast whose target depends on an overridable header.
    /// Native IR currently retains only its resolved target width.
    pub header_dependent_cast: bool,
    /// What analyzing the signature warned about.
    pub warnings: Vec<crate::ir::AnalyzerWarning>,
    /// The members Celox declares for the interface's clocking blocks (see
    /// `clocking::variables`): its instances bind them, but no contract of
    /// another language names them.
    pub internal: Vec<String>,
}

/// The prototype of an interface, with what its public form leaves out.
pub(super) struct Prototype {
    pub(super) prototype: InterfacePrototype,
    pub(super) properties: super::interface_ast::SignatureMembers,
    /// What analyzing the signature of a specialization takes.
    pub(super) source: super::interface_ast::SignatureSource,
}

pub fn interface_prototypes(
    sources: &[(&str, &Path)],
) -> Result<Vec<InterfacePrototype>, AnalyzerError> {
    interface_prototypes_for(sources, None)
}

pub fn interface_prototypes_for(
    sources: &[(&str, &Path)],
    selected: Option<&HashSet<String>>,
) -> Result<Vec<InterfacePrototype>, AnalyzerError> {
    interface_prototypes_with_options(sources, selected, crate::AnalysisOptions::default())
}

/// Analyze interface prototypes from already-parsed compilation units.
pub fn interface_prototypes_from_parsed(
    parsed: &[&crate::ParsedSource],
    selected: Option<&HashSet<String>>,
    options: crate::AnalysisOptions,
) -> Result<Vec<InterfacePrototype>, AnalyzerError> {
    Ok(
        prototypes_from_parsed(parsed, selected, options, Packages::Full)?
            .into_iter()
            .map(|prototype| prototype.prototype)
            .collect(),
    )
}

pub(super) fn prototypes_from_parsed_without_packages(
    parsed: &[&crate::ParsedSource],
    selected: Option<&HashSet<String>>,
    options: crate::AnalysisOptions,
) -> Result<Vec<Prototype>, AnalyzerError> {
    prototypes_from_parsed(parsed, selected, options, Packages::None)
}

pub(super) fn prototypes_from_parsed_with_packages(
    parsed: &[&crate::ParsedSource],
    selected: Option<&HashSet<String>>,
    options: crate::AnalysisOptions,
) -> Result<Vec<Prototype>, AnalyzerError> {
    prototypes_from_parsed(parsed, selected, options, Packages::Declarations)
}

fn prototypes_from_parsed(
    parsed: &[&crate::ParsedSource],
    selected: Option<&HashSet<String>>,
    options: crate::AnalysisOptions,
    analyze_packages: Packages,
) -> Result<Vec<Prototype>, AnalyzerError> {
    if selected.is_some_and(HashSet::is_empty) {
        return Ok(Vec::new());
    }
    let files = parsed
        .iter()
        .map(|source| File::of_tree(source.code(), source.tree().clone()))
        .collect::<Vec<_>>();
    let paths = parsed
        .iter()
        .map(|source| source.path())
        .collect::<Vec<_>>();
    prototypes_from_files(&files, &paths, selected, options, analyze_packages)
}

/// Analyze interface prototypes using the selected compatibility policy.
pub fn interface_prototypes_with_options(
    sources: &[(&str, &Path)],
    selected: Option<&HashSet<String>>,
    options: crate::AnalysisOptions,
) -> Result<Vec<InterfacePrototype>, AnalyzerError> {
    Ok(prototypes(sources, selected, options, Packages::Full)?
        .into_iter()
        .map(|prototype| prototype.prototype)
        .collect())
}

/// What of the packages building prototypes analyzes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Packages {
    None,
    /// Their declarations, no executable body.
    Declarations,
    Full,
}

fn prototypes(
    sources: &[(&str, &Path)],
    selected: Option<&HashSet<String>>,
    options: crate::AnalysisOptions,
    analyze_packages: Packages,
) -> Result<Vec<Prototype>, AnalyzerError> {
    if selected.is_some_and(HashSet::is_empty) {
        return Ok(Vec::new());
    }
    // The declarations a `duplicate_module` diagnostic leaves out are not
    // parsed for the interfaces either.
    let files: Vec<_> = crate::source_tree::parse_units(sources, options.first_duplicate_module)?
        .into_iter()
        .zip(sources)
        .map(|((tree, _), (code, _))| File::of_tree(code, tree))
        .collect();
    let paths: Vec<_> = sources.iter().map(|(_, path)| *path).collect();
    prototypes_from_files(&files, &paths, selected, options, analyze_packages)
}

/// The definitions an interface signature needs to resolve its clocking
/// inputs (14.5, 25.9). Follow inner instances across source files so
/// that imports and compilation-unit declarations are available where
/// each interface is declared, including for a specialization.
fn signature_definitions(
    files: &[File<'_>],
    nested: &HashSet<String>,
) -> Converted<HashMap<String, (usize, ScopeHandle)>> {
    let mut definitions = HashMap::default();
    if nested.is_empty() {
        return Ok(definitions);
    }
    let mut interfaces = HashMap::default();
    for (index, file) in files.iter().enumerate() {
        for (scope, unit) in roots(&file.syntax_tree)? {
            if unit.kind == native::UnitKind::Interface {
                interfaces.insert(native_name(&unit.name), (index, scope, unit));
            }
        }
    }
    let mut pending = nested.iter().cloned().collect::<Vec<_>>();
    while let Some(name) = pending.pop() {
        let Some((index, scope, unit)) = interfaces.remove(&name) else {
            continue;
        };
        let native = files[index].syntax_tree.declarations();
        for item in body_items(unit, native)? {
            if let native::BodyItemKind::Instance(id) = native.body_item(item).kind {
                pending.push(
                    files[index]
                        .syntax_tree
                        .instantiated_key(native.instantiation(id))
                        .to_owned(),
                );
            }
        }
        definitions.insert(name, (index, scope));
    }
    Ok(definitions)
}

fn prototypes_from_files(
    files: &[File<'_>],
    paths: &[&Path],
    selected: Option<&HashSet<String>>,
    options: crate::AnalysisOptions,
    analyze_packages: Packages,
) -> Result<Vec<Prototype>, AnalyzerError> {
    let declaration_warnings: Vec<_> = files
        .iter()
        .map(|file| super::warnings::components(&file.syntax_tree))
        .collect();
    let mut source_warnings = Vec::new();
    for declarations in &declaration_warnings {
        for (name, warnings) in declarations {
            if selected.is_none_or(|names| names.contains(name)) {
                super::warnings::append(&mut source_warnings, warnings.iter().cloned());
            }
        }
    }
    let design = Design::collect_selected(files, selected)
        .map_err(|error| error.with_warnings(source_warnings.clone()))?;
    let mut declarations = design
        .interfaces
        .values()
        .filter(|interface| selected.is_none_or(|names| names.contains(&interface.name)))
        .collect::<Vec<_>>();
    declarations.sort_by(|left, right| left.name.cmp(&right.name));
    let timescales = if declarations.is_empty() {
        None
    } else {
        Some(Arc::new(
            super::timescales::Timescales::collect_with_options(
                &files
                    .iter()
                    .zip(paths)
                    .map(|(file, path)| (&file.syntax_tree, *path))
                    .collect::<Vec<_>>(),
                options.clone(),
            )?,
        ))
    };
    let trees = files
        .iter()
        .zip(paths)
        .map(|(file, path)| (&file.syntax_tree, *path))
        .collect::<Vec<_>>();
    let mut nested = HashSet::default();
    for decl in &declarations {
        if !decl.clockings.is_empty()
            && interface_binding::reads_inner_interface(
                &files[decl.file].syntax_tree.scoped(decl.scope)?,
            )?
        {
            nested.insert(decl.name.clone());
        }
    }
    let definitions = signature_definitions(files, &nested)?;
    let mut packages = if analyze_packages != Packages::None {
        // Only the packages the interfaces name, and those they depend on:
        // the classes of others may use the virtual interface types these
        // prototypes declare.
        // Those the compilation units of their sources import are visible
        // in them too (IEEE 1800-2023 3.12.1, 26.3); only those units are
        // analyzed.
        let mut needed = HashSet::default();
        let mut units = HashSet::default();
        for (index, scope) in declarations
            .iter()
            .map(|decl| (decl.file, decl.scope))
            .chain(definitions.values().copied())
        {
            let tree = &files[index].syntax_tree;
            let scoped = tree.scoped(scope)?;
            needed.extend(super::imports::ScopeImports::from_scope(&scoped)?.packages);
            if units.insert(paths[index].to_path_buf()) {
                let unit = tree.compilation_scope();
                needed.extend(super::imports::ScopeImports::from_scope(&unit)?.packages);
            }
        }
        packages::Packages::analyze_needed(
            &trees,
            &needed,
            &units,
            options,
            analyze_packages == Packages::Declarations,
        )
        .map_err(|error| error.with_warnings(source_warnings))?
    } else {
        // Clocking skews are in design ticks even for an interface that
        // does not need package declarations.
        let mut packages = packages::Packages::default();
        if let Some(timescales) = &timescales {
            packages.timescales = timescales.clone();
        }
        packages
    };
    let mut sources = HashMap::default();
    for (name, (index, _)) in definitions {
        let tree = sources
            .entry(index)
            .or_insert_with(|| Arc::new(files[index].syntax_tree.clone()));
        packages
            .interface_sources
            .insert(name, (tree.clone(), paths[index].to_owned()));
    }
    let packages = Arc::new(packages);
    let package_warnings = packages.warnings().to_vec();
    let mut package_design = packages.design();
    let mut used_names = design
        .modules
        .keys()
        .chain(design.interfaces.keys())
        .cloned()
        .collect::<HashSet<_>>();
    let mut found = package_warnings.clone();
    declarations
        .into_iter()
        .map(|interface| {
            let warnings = declaration_warnings[interface.file]
                .get(&interface.name)
                .cloned()
                .unwrap_or_default();
            super::warnings::append(&mut found, warnings.iter().cloned());
            let prototype = (|| -> Result<Prototype, AnalyzerError> {
                let prefix = format!("__celox_interface_{}", interface.name);
                let mut probe_name = prefix.clone();
                let mut index = 0;
                while !used_names.insert(probe_name.clone()) {
                    probe_name = format!("{prefix}_{index}");
                    index += 1;
                }
                let time_declarations = timescales
                    .as_ref()
                    .unwrap()
                    .declaration_statements(&interface.name)?;
                let behavior_functions = interface
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        Item::Process(span) => Some(*span),
                        Item::Member(index) => interface.members[*index].initializer,
                        _ => None,
                    })
                    .flat_map(|span| interface.referenced(span))
                    .filter(|name| interface.function(name).is_some())
                    .map(str::to_string)
                    .collect::<HashSet<_>>();
                let behavior_captures = interface.captured_members(
                    &interface.function_closure(&behavior_functions),
                    &files[interface.file],
                );
                let (module, properties, source) = {
                    let file = &files[interface.file];
                    let scoped = interface_binding::signature_view(
                        &file.syntax_tree.scoped(interface.scope)?,
                        nested.contains(&interface.name),
                    )?;
                    let members = interface
                        .members
                        .iter()
                        .map(|m| m.name.clone())
                        .collect::<Vec<_>>();
                    interface_ast::signature(
                        &scoped,
                        paths[interface.file],
                        &packages,
                        &mut package_design,
                        probe_name.clone(),
                        &members,
                        &interface.names,
                    )
                    .map_err(|error| virtual_interface_reference(error, &interface.name))?
                };
                let prototype = InterfacePrototype {
                    name: interface.name.clone(),
                    internal: interface.clocking_members.clone(),
                    warnings: warnings::components(&files[interface.file].syntax_tree)
                        .remove(&interface.name)
                        .unwrap_or_default(),
                    header_dependent_cast: interface
                        .header_dependent_cast(&files[interface.file])?,
                    module,
                    time_declarations,
                    parameters: interface
                        .parameters
                        .iter()
                        .map(|parameter| parameter.name.clone())
                        .collect(),
                    driven: interface
                        .members
                        .iter()
                        .filter(|member| {
                            let written = |span: &Span, name: &String, root: &str| {
                                name == root
                                    && interface.lvalues.contains(&span.0)
                                    && !interface.functions.iter().any(|function| {
                                        function.span.0 <= span.0 && span.1 <= function.span.1
                                    })
                            };
                            // A synchronous drive `cb.x <= e` writes the signal
                            // `x` of clockvar `cb.x` (14.16), whose reference
                            // is to `cb`.
                            let file = &files[interface.file];
                            member.initializer.is_some()
                                || behavior_captures.members.get(&member.name)
                                    == Some(&Direction::Output)
                                || interface
                                    .references
                                    .iter()
                                    .any(|(span, name)| written(span, name, &member.name))
                                || interface
                                    .clocking_outputs
                                    .iter()
                                    .any(|(block, var, signal)| {
                                        signal == &member.name
                                            && interface.references.iter().any(|(span, name)| {
                                                written(span, name, block)
                                                    && file.next_member(*span).as_ref() == Some(var)
                                            })
                                    })
                        })
                        .map(|member| member.name.clone())
                        .collect(),
                    has_behavior: interface
                        .items
                        .iter()
                        .any(|item| matches!(item, Item::Process(_)))
                        || interface
                            .members
                            .iter()
                            .any(|member| member.initializer.is_some()),
                    modports: interface
                        .modports
                        .iter()
                        .map(|(name, items)| {
                            (
                                name.clone(),
                                items
                                    .iter()
                                    .map(|item| match item {
                                        ModportItem::Member(direction, name) => {
                                            (name.clone(), direction.keyword().to_string())
                                        }
                                        ModportItem::Ref(name) => (name.clone(), "ref".to_string()),
                                        ModportItem::Clocking(name) => {
                                            (name.clone(), "clocking".to_string())
                                        }
                                        ModportItem::Import(name) => {
                                            (name.clone(), "import".to_string())
                                        }
                                    })
                                    .collect(),
                            )
                        })
                        .collect(),
                };
                Ok(Prototype {
                    prototype,
                    properties,
                    source,
                })
            })();
            prototype
                .map(|mut built| {
                    let prototype = &mut built.prototype;
                    prototype.warnings = package_warnings.clone();
                    for warning in warnings {
                        if !prototype.warnings.contains(&warning) {
                            prototype.warnings.push(warning);
                        }
                    }
                    built
                })
                .map_err(|error| error.with_warnings(found.clone()))
        })
        .collect::<Result<Vec<_>, AnalyzerError>>()
}

type Span = (usize, usize);

fn roots(tree: &SyntaxTree) -> Converted<Vec<(ScopeHandle, &native::Unit)>> {
    let declarations = tree.declarations();
    let mut pending = declarations
        .source_items
        .iter()
        .filter_map(|item| match item.kind {
            native::SourceItemKind::Unit(id) => Some(ScopeHandle::SourceUnit(id)),
            _ => None,
        })
        .collect::<Vec<_>>();
    pending.reverse();
    let mut result = Vec::new();
    let mut seen = HashSet::default();
    while let Some(handle) = pending.pop() {
        if !seen.insert(handle) {
            return Err(AnalyzerError::Parse(
                "repeated native interface root".into(),
            ));
        }
        let unit = handle
            .unit(declarations)
            .ok_or_else(|| unsupported("missing native interface root"))?;
        pending.extend(unit.children.iter().rev().map(|id| ScopeHandle::Unit(*id)));
        result.push((handle, unit));
    }
    Ok(result)
}
fn body_items(unit: &native::Unit, declarations: &native::Declarations) -> Converted<Vec<BodyId>> {
    let mut pending = unit.items.iter().rev().copied().collect::<Vec<_>>();
    let mut result = Vec::new();
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            return Err(AnalyzerError::Parse(
                "repeated native interface body item".into(),
            ));
        }
        result.push(id);
        match &declarations.body_item(id).kind {
            native::BodyItemKind::Region(items)
            | native::BodyItemKind::Block { items, .. }
            | native::BodyItemKind::Unconverted { items, .. } => {
                pending.extend(items.iter().rev().copied())
            }
            native::BodyItemKind::Conditional {
                then_body,
                otherwise,
                ..
            } => {
                pending.extend(otherwise);
                pending.push(*then_body);
            }
            native::BodyItemKind::Case { arms, .. } => {
                pending.extend(arms.iter().rev().map(|arm| arm.body))
            }
            native::BodyItemKind::Loop { body, .. } => pending.push(*body),
            _ => {}
        }
    }
    Ok(result)
}

/// Explicit and implicit generate scopes (27.3, 27.5).
pub(super) fn generate_blocks(
    unit: &native::Unit,
    native: &native::Declarations,
) -> Converted<HashSet<BodyId>> {
    let mut ids = HashSet::default();
    for id in body_items(unit, native)? {
        match &native.body_item(id).kind {
            native::BodyItemKind::Block { .. } => {
                ids.insert(id);
            }
            native::BodyItemKind::Loop { body, .. } => {
                ids.insert(*body);
            }
            native::BodyItemKind::Conditional {
                then_body,
                otherwise,
                ..
            } => {
                for id in std::iter::once(then_body).chain(otherwise) {
                    if !matches!(
                        native.body_item(*id).kind,
                        native::BodyItemKind::Conditional { .. }
                    ) {
                        ids.insert(*id);
                    }
                }
            }
            native::BodyItemKind::Case { arms, .. } => {
                for arm in arms {
                    if !matches!(
                        native.body_item(arm.body).kind,
                        native::BodyItemKind::Conditional { .. }
                    ) {
                        ids.insert(arm.body);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(ids)
}

fn block_spans(unit: &native::Unit, file: &File<'_>) -> Converted<Vec<Span>> {
    let native = file.syntax_tree.declarations();
    generate_blocks(unit, native)?
        .into_iter()
        .map(|id| file.span(native.body_item(id).tokens))
        .collect()
}

/// Direction inference runs before specialization. A call written with
/// an instance path may still reach a helper of this module. Follow only
/// declared instance and generate names. A method or a similarly named
/// function of a different module cannot make a local routine reachable.
fn callback_instance(
    design: &Design<'_>,
    module: &ModuleDecl,
    unit: &native::Unit,
    hidden: &HashSet<String>,
    procedural: &ProceduralScopes,
    mut id: ExprId,
) -> bool {
    let file = &design.files[module.file];
    let native = file.syntax_tree.declarations();
    let mut path = Vec::new();
    let base = loop {
        match &native
            .expression(expression_binding::ungroup(id, native))
            .kind
        {
            native::ExprKind::Member {
                expression,
                separator,
                name,
            } if separator == "." => {
                path.push(native_name(name));
                id = *expression;
            }
            native::ExprKind::Select {
                expression,
                dimension,
            } if matches!(dimension.kind, native::DimensionKind::Index(_)) => {
                // The index chooses the instance, not its declaration.
                id = *expression;
            }
            native::ExprKind::Name(name) => {
                path.push(native_name(name));
                break name;
            }
            _ => return false,
        }
    };
    path.reverse();
    let rooted = path[0] == "$root";
    let path = &path[usize::from(rooted)..];
    let Some((first, rest)) = path.split_first() else {
        return false;
    };
    if !rooted
        && (hidden.contains(first)
            || procedural.hides(first, file.name_span(base).0)
            || !scope::scope_name_unshadowed(
                native,
                unit,
                first,
                native.expression(id).tokens.start,
            ))
    {
        return false;
    }
    let reaches_module = |parent: &ModuleDecl, mut remaining: &[String]| {
        let mut owner = parent;
        while !remaining.is_empty() {
            let Some((child, count)) = design.child_module(owner, remaining) else {
                return false;
            };
            remaining = &remaining[count..];
            owner = child;
        }
        owner.name == module.name
    };
    if let Some(owner) = design.modules.get(first)
        && (rooted || first == &module.name || !rest.is_empty())
    {
        return reaches_module(owner, rest);
    }
    // A relative path may start at an enclosing instance or generate
    // block (23.8.1). Only a path to this declaration is relevant. A
    // different parent may use the same name for an unrelated instance.
    if rooted {
        return false;
    }
    if rest.is_empty() {
        // The instance itself can be inside a generate block.
        return design.files.iter().any(|file| {
            file.syntax_tree
                .declarations()
                .instantiations
                .iter()
                .any(|decl| {
                    file.syntax_tree.instantiated_key(decl) == module.name
                        && decl
                            .instances
                            .iter()
                            .any(|instance| native_name(&instance.name) == *first)
                })
        });
    }
    design
        .modules
        .values()
        .any(|parent| reaches_module(parent, path))
}

/// The module subroutines C can call, directly or through another SV
/// routine (35.7, 35.8). Match SV names, including when the export
/// declares a different C name. A declaration in a generate block or
/// a method with the same name belongs to another scope.
fn callback_bodies(
    design: &Design<'_>,
    module: &ModuleDecl,
    file: &File<'_>,
    unit: &native::Unit,
) -> Converted<HashSet<BodyId>> {
    let native = file.syntax_tree.declarations();
    // Only declarations in this module scope can hide a qualifier in
    // every callback. A generate region is transparent, its blocks are not.
    let mut items = Vec::new();
    let mut pending = Vec::new();
    let mut members: Vec<_> = unit.items.iter().rev().copied().collect();
    while let Some(id) = members.pop() {
        match &native.body_item(id).kind {
            native::BodyItemKind::Region(children) => {
                members.extend(children.iter().rev().copied());
                continue;
            }
            native::BodyItemKind::Dpi(dpi) => {
                let export = native.dpi_declaration(*dpi);
                if !export.import {
                    pending.push(native_name(&export.name));
                }
            }
            _ => {}
        }
        items.push(id);
    }
    let mut reachable = HashSet::default();
    if pending.is_empty() {
        return Ok(reachable);
    }
    let mut routines = HashMap::default();
    let mut hidden: HashSet<_> = unit
        .parameters
        .iter()
        .flatten()
        .map(|p| native_name(&p.name))
        .chain(module.ports.iter().map(|port| port.name.clone()))
        .collect();
    for id in items {
        hidden.extend(imports::item_names(id, &file.syntax_tree));
        if let native::BodyItemKind::Subroutine(sub) = native.body_item(id).kind {
            let routine = native.subroutine(sub);
            if routine.scope.is_empty() {
                routines.insert(native_name(&routine.name), (id, routine));
            }
        }
    }
    let procedural = ProceduralScopes::collect(unit, file)?;
    let candidates: HashSet<_> = routines.keys().cloned().collect();
    let local = |id| match &native
        .expression(expression_binding::ungroup(id, native))
        .kind
    {
        native::ExprKind::Name(name) => Some(name),
        native::ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "."
            && candidates.contains(&native_name(name))
            && callback_instance(design, module, unit, &hidden, &procedural, *expression) =>
        {
            Some(name)
        }
        _ => None,
    };
    // Index calls by position so a chain of helpers does not rescan the
    // source for each routine.
    let mut calls = Vec::new();
    for expr in &native.expressions {
        if let native::ExprKind::Call { expression, .. } = expr.kind
            && unit.body.start <= expr.tokens.start
            && expr.tokens.end <= unit.body.end
            && let Some(name) = local(expression)
        {
            calls.push((expr.tokens.start, name));
        }
    }
    calls.sort_unstable_by_key(|&(at, _)| at);
    while let Some(name) = pending.pop() {
        let Some((id, routine)) = routines.remove(&name) else {
            continue;
        };
        reachable.insert(id);
        let body = routine.body_tokens;
        let first = calls.partition_point(|&(at, _)| at < body.start);
        let end = calls.partition_point(|&(at, _)| at < body.end);
        pending.extend(calls[first..end].iter().map(|(_, name)| native_name(name)));
        // A task enable may omit the argument list (13.5).
        for &statement in &routine.authored_statements {
            if let native::StatementKind::Expression(expr) = native.statement(statement).kind
                && let Some(name) = local(expr)
            {
                pending.push(native_name(name));
            }
        }
    }
    Ok(reachable)
}

pub(crate) fn body_component_references(tree: &SyntaxTree) -> HashSet<String> {
    tree.declarations()
        .instantiations
        .iter()
        .map(|instance| tree.instantiated_key(instance).to_owned())
        .collect()
}

/// The subroutines of an interface that a virtual interface names are
/// analyzed apart from its instances, for every instance a handle may
/// select; a hierarchical name they do not declare denotes an object
/// relative to the instance (IEEE 1800-2023 23.8), which that analysis
/// cannot resolve, so it is rejected rather than looked up there.
fn virtual_interface_reference(error: AnalyzerError, interface: &str) -> AnalyzerError {
    match error {
        AnalyzerError::HierarchicalReference { path, .. } => unsupported(format!(
            "hierarchical name `{path}` in a task or function of interface `{interface}`, which a virtual interface names"
        )),
        AnalyzerError::WithWarnings { error, warnings } => AnalyzerError::WithWarnings {
            error: Box::new(virtual_interface_reference(*error, interface)),
            warnings,
        },
        AnalyzerError::WithLocation { error, location } => AnalyzerError::WithLocation {
            error: Box::new(virtual_interface_reference(*error, interface)),
            location,
        },
        error => error,
    }
}

fn unsupported(construct: impl Into<String>) -> AnalyzerError {
    AnalyzerError::Unsupported(construct.into())
}

/// Lexical qualified spelling for contract discovery, before package binding.
fn expression_name(id: ExprId, native: &native::Declarations) -> Option<String> {
    match &native
        .expression(expression_binding::ungroup(id, native))
        .kind
    {
        native::ExprKind::Name(name) => Some(native_name(name)),
        native::ExprKind::Member {
            expression,
            separator,
            name,
        } if separator == "::" => Some(format!(
            "{}::{}",
            expression_name(*expression, native)?,
            native_name(name)
        )),
        _ => None,
    }
}

fn native_name(name: &native::Name) -> String {
    normalize_identifier(&name.spelling)
}

/// Positions in the elaborated token stream, used by the interface planner
/// when one compilation unit contains tokens from a bind in another. Original
/// source locations remain on the syntax tree for diagnostics.
struct BoundTokens {
    text: String,
    starts: Vec<usize>,
    names: HashMap<native::Origin, Span>,
}

impl BoundTokens {
    fn new(native: &native::Declarations) -> Self {
        let mut text = String::new();
        let mut starts = Vec::with_capacity(native.token_slice().len() + 1);
        let mut names = HashMap::default();
        for token in native.token_slice().iter() {
            let start = text.len();
            starts.push(start);
            text.push_str(token.text);
            if !token.is_trivia() {
                names.insert(token.origin, (start, text.len()));
            }
        }
        starts.push(text.len());
        Self {
            text,
            starts,
            names,
        }
    }
}

struct File<'a> {
    bound: Option<BoundTokens>,
    code: &'a str,
    syntax_tree: SyntaxTree,
    /// The spans of all tokens other than white space and comments, in order.
    tokens: Vec<Span>,
    /// The start offsets of the identifier tokens.
    identifiers: HashSet<usize>,
    /// The start offsets of the module or interface names of instantiations
    /// and of struct and union member names, which live in other name spaces
    /// than handles.
    type_names: HashSet<usize>,
}

impl<'a> File<'a> {
    fn of_tree(code: &'a str, syntax_tree: SyntaxTree) -> Self {
        let path = syntax_tree.compilation_path();
        let native = syntax_tree.declarations();
        let mut tokens = Vec::new();
        let mut identifiers = HashSet::default();
        let mut type_names = HashSet::default();
        let bound = (native.sources.has_imported_sources()
            || native.sources.files().len() > 1
            || code.is_empty())
        .then(|| BoundTokens::new(native));
        for (i, token) in native.token_slice().iter().enumerate() {
            if token.is_trivia() {
                continue;
            }
            if let Some(bound) = &bound {
                tokens.push((bound.starts[i], bound.starts[i + 1]));
            } else {
                let span = native.sources.invocation(token.origin);
                if native.sources.file(span.file).path == path {
                    tokens.push((span.start, span.end));
                }
            }
        }
        let local_start = |name: &native::Name| {
            if let Some(bound) = &bound {
                return bound.names.get(&name.origin).map(|span| span.0);
            }
            let span = native.sources.invocation(name.origin);
            (native.sources.file(span.file).path == path).then_some(span.start)
        };
        let mut mark = |name: &native::Name| identifiers.extend(local_start(name));
        for expression in &native.expressions {
            match &expression.kind {
                native::ExprKind::Name(name) | native::ExprKind::Member { name, .. } => mark(name),
                _ => {}
            }
        }
        for unit in native.all_units() {
            for port in &unit.ports {
                match &port.kind {
                    native::PortKind::Named(name) | native::PortKind::Explicit { name, .. } => {
                        mark(name)
                    }
                    _ => {}
                }
            }
        }
        for declaration in &native.instantiations {
            for instance in &declaration.instances {
                mark(&instance.name);
            }
        }
        for declaration in &native.data_declarations {
            if let native::DataDeclaration::Variables(declaration)
            | native::DataDeclaration::Constructed(declaration) = declaration
            {
                for variable in &declaration.variables {
                    mark(&variable.name);
                }
            }
        }
        for declaration in &native.net_declarations {
            for variable in &declaration.variables {
                mark(&variable.name);
            }
        }
        for instance in &native.instantiations {
            type_names.extend(local_start(&instance.name));
        }
        for ty in &native.types {
            if let native::DataTypeKind::Struct { fields, .. } = &ty.kind {
                for field in fields {
                    type_names.extend(local_start(&field.name));
                }
            }
        }
        tokens.sort_unstable();
        tokens.dedup();
        Self {
            bound,
            code,
            syntax_tree,
            tokens,
            identifiers,
            type_names,
        }
    }
    fn range_span(&self, range: native::TokenRange) -> Option<Span> {
        if let Some(bound) = &self.bound {
            let native = self.syntax_tree.declarations();
            let mut significant =
                (range.start..range.end).filter(|&i| !native.token_slice().at(i).is_trivia());
            let first = significant.next()?;
            let last = significant.next_back().unwrap_or(first);
            return Some((bound.starts[first], bound.starts[last + 1]));
        }
        let native = self.syntax_tree.declarations();
        native
            .token_slice()
            .get_range(range.range())?
            .filter(|token| !token.is_trivia())
            .map(|token| native.sources.invocation(token.origin))
            .fold(None, |range, span| {
                Some(match range {
                    None => (span.start, span.end),
                    Some((start, end)) => (start.min(span.start), end.max(span.end)),
                })
            })
    }
    /// Start of an expression in this file's handle-reference index. A
    /// bound instance may supply an actual authored in another file.
    fn local_start(&self, range: native::TokenRange) -> Option<usize> {
        let native = self.syntax_tree.declarations();
        if self.bound.is_some() {
            return self.range_span(range).map(|span| span.0);
        }
        let token = native
            .token_slice()
            .get_range(range.range())?
            .find(|token| !token.is_trivia())?;
        let span = native.sources.invocation(token.origin);
        (native.sources.file(span.file).path == self.syntax_tree.compilation_path())
            .then_some(span.start)
    }
    fn span(&self, range: native::TokenRange) -> Converted<Span> {
        self.range_span(range)
            .ok_or_else(|| unsupported("interface elaboration of an empty node"))
    }
    /// The span of `unit` from its first token to its end keyword. The
    /// instantiation of a bind directive into `unit` is among its tokens with
    /// the offsets of the directive (`source_tree::binds`), which a span
    /// over all of them would reach.
    fn unit_span(&self, unit: &native::Unit) -> Converted<Span> {
        if self.bound.is_some() {
            return self.span(unit.tokens);
        }
        let native = self.syntax_tree.declarations();
        let mut tokens = native
            .token_slice()
            .get_range(unit.tokens.range())
            .into_iter()
            .flatten()
            .filter(|token| !token.is_trivia())
            .map(|token| native.sources.invocation(token.origin));
        let first = tokens
            .next()
            .ok_or_else(|| unsupported("interface elaboration of an empty node"))?;
        let last = tokens.next_back().unwrap_or(first);
        Ok((first.start, last.end))
    }
    fn name_span(&self, name: &native::Name) -> Span {
        if let Some(bound) = &self.bound
            && let Some(span) = bound.names.get(&name.origin)
        {
            return *span;
        }
        let span = self
            .syntax_tree
            .declarations()
            .sources
            .invocation(name.origin);
        (span.start, span.end)
    }
    fn expression_span(&self, id: ExprId) -> Converted<Span> {
        self.span(self.syntax_tree.declarations().expression(id).tokens)
    }

    fn token_span(&self, (start, end): Span) -> Span {
        let index = self
            .tokens
            .partition_point(|&(_, token_end)| token_end <= end);
        let end = index
            .checked_sub(1)
            .map(|index| self.tokens[index].1)
            .filter(|&token_end| token_end > start)
            .unwrap_or(start);
        (start, end)
    }

    fn binding_span(&self, binding: &package_owners::Binding) -> Result<Span, AnalyzerError> {
        if self.bound.is_some() {
            return self.span(
                self.syntax_tree
                    .declarations()
                    .package_binding(binding.id)
                    .tokens,
            );
        }
        binding
            .original
            .map(|range| self.token_span(range))
            .ok_or_else(|| unsupported("interface elaboration of an empty import"))
    }

    fn text(&self, (start, end): Span) -> &str {
        self.bound
            .as_ref()
            .map_or(self.code, |bound| bound.text.as_str())
            .get(start..end)
            .expect("a planner token span")
    }

    fn previous_token(&self, start: usize) -> Option<&str> {
        let index = self.tokens.partition_point(|&(_, end)| end <= start);
        index
            .checked_sub(1)
            .map(|index| self.text(self.tokens[index]))
    }

    /// The name in the member selection immediately after `base`.
    fn next_member(&self, base: Span) -> Option<String> {
        let index = self.tokens.partition_point(|&(start, _)| start < base.1);
        if self.text(*self.tokens.get(index)?) != "." {
            return None;
        }
        Some(normalize_identifier(
            self.text(*self.tokens.get(index + 1)?),
        ))
    }

    /// The references `h<selects>.item` and bare `h` in `span` to a name
    /// `h` that `is_handle` accepts. The references are found in the tokens,
    /// as the parser represents `h.item` either as a hierarchical name or as
    /// a member select of `h`.
    fn handle_references(
        &self,
        span: Span,
        is_handle: impl Fn(&str) -> bool,
    ) -> Vec<TokenReference> {
        let mut references = Vec::new();
        let first = self.tokens.partition_point(|&(start, _)| start < span.0);
        let last = self.tokens.partition_point(|&(start, _)| start < span.1);
        let tokens = &self.tokens[first..last];
        for (index, &token) in tokens.iter().enumerate() {
            if !self.identifiers.contains(&token.0) || self.type_names.contains(&token.0) {
                continue;
            }
            let handle = normalize_identifier(self.text(token));
            if !is_handle(&handle)
                || matches!(self.previous_token(token.0), Some("." | "::"))
                || self.next_token(token.1) == Some("::")
            {
                continue;
            }
            // Element selects, then `.item`.
            let mut next = index + 1;
            while next < tokens.len() && self.text(tokens[next]) == "[" {
                let mut depth = 0usize;
                while next < tokens.len() {
                    match self.text(tokens[next]) {
                        "[" => depth += 1,
                        "]" => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    next += 1;
                }
                next += 1;
            }
            let item = (next + 1 < tokens.len()
                && self.text(tokens[next]) == "."
                && self.identifiers.contains(&tokens[next + 1].0))
            .then(|| {
                (
                    normalize_identifier(self.text(tokens[next + 1])),
                    tokens[next + 1],
                )
            });
            let selects = match &item {
                Some(_) if !self.text((token.1, tokens[next].0)).trim().is_empty() => {
                    Some((token.1, tokens[next].0))
                }
                _ => None,
            };
            references.push(TokenReference {
                handle,
                selects,
                item,
                span: token,
            });
        }
        references
    }

    fn next_token(&self, end: usize) -> Option<&str> {
        let index = self.tokens.partition_point(|&(start, _)| start < end);
        self.tokens.get(index).map(|&span| self.text(span))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Input,
    Output,
}

impl Direction {
    fn keyword(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Output => "output",
        }
    }
}

/// An overridable parameter of an interface.
struct InterfaceParameter {
    name: String,
    /// The data type, unless implicit.
    data_type: Option<Span>,
    default: Option<Span>,
}

/// Imports needed to infer calls made by interface members.
enum HeaderForm {
    Constant,
    Import {
        imports: Vec<(String, Option<String>)>,
    },
}

/// A variable or net declared in the interface scope.
struct Member {
    name: String,
    variable: bool,
    /// The declared data type, unless implicit.
    data_type: Option<Span>,
    /// The unpacked dimensions of the declarator.
    dimensions: Vec<Span>,
    /// The initializer of a variable.
    initializer: Option<Span>,
}

struct Function {
    name: String,
    span: Span,
}

enum Item {
    /// An overridable parameter, by index into `InterfaceDecl::parameters`.
    Parameter(usize),
    Constant {
        span: Span,
        header: HeaderForm,
    },
    Member(usize),
    Function,
    /// A process, continuous assignment, genvar, or generate construct.
    Process(Span),
}

enum ModportItem {
    Member(Direction, String),
    Ref(String),
    Clocking(String),
    Import(String),
}

/// Members used by a set of interface subroutines (25.7).
#[derive(Default)]
struct Captures {
    members: HashMap<String, Direction>,
    /// Targets that must refer to the owner's storage across a port.
    clocking_driven: HashSet<String>,
}

struct InterfaceDecl {
    scope: crate::source_tree::ScopeHandle,
    name: String,
    file: usize,
    /// The start of the declaration in its file.
    start: usize,
    /// Whether the header has a parameter port list, which makes a body
    /// `parameter` a localparam.
    has_parameter_port_list: bool,
    /// Whether the declaration uses macros or other compiler directives.
    uses_macros: bool,
    parameters: Vec<InterfaceParameter>,
    /// Value parameters and localparams whose instance paths VPI can observe.
    reflected_parameters: Vec<String>,
    type_parameters: Vec<String>,
    parameter_order: Vec<String>,
    items: Vec<Item>,
    members: Vec<Member>,
    has_ports: bool,
    functions: Vec<Function>,
    modports: HashMap<String, Vec<ModportItem>>,
    /// The names declared in the interface scope.
    names: HashSet<String>,
    /// The covergroup types the interface declares (IEEE 1800-2023 19.3),
    /// with the spans of their declarations.
    covergroups: HashMap<String, Span>,
    /// The spans of the type declarations of the interface, by name, which
    /// a member or a local of a function may take its type from: one that
    /// holds a handle of a covergroup of the interface names the covergroup,
    /// or another type declaration that does.
    types: HashMap<String, Span>,
    /// The references to interface-scope names in the interface text.
    references: Vec<(Span, String)>,
    /// The start offsets of the assignment targets in the interface text.
    lvalues: HashSet<usize>,
    /// The event and helper signals of each clocking block of the interface.
    clockings: HashMap<String, Vec<String>>,
    /// The members the clocking blocks declare, in declaration order.
    clocking_members: Vec<String>,
    /// The output and inout clockvars of the clocking blocks, by block, which
    /// a synchronous drive `cb.x <= e` writes.
    clocking_outputs: Vec<(String, String, String)>,
}

impl InterfaceDecl {
    fn header_dependent_cast(&self, file: &File<'_>) -> Result<bool, AnalyzerError> {
        let mut spans = self.declaration_spans();
        spans.extend(
            self.function_closure(&self.declaration_functions())
                .iter()
                .filter_map(|name| self.function(name).map(|function| function.span)),
        );
        let mut dependent = self
            .parameters
            .iter()
            .map(|parameter| parameter.name.as_str())
            .collect::<HashSet<_>>();
        let native = file.syntax_tree.declarations();
        // Declaration names are not expression references in the native tree.
        // Include them in the dependency closure so a localparam or typedef
        // alias of a header parameter cannot hide a dependent cast target.
        let declarations = native
            .parameter_declarations
            .iter()
            .flat_map(|declaration| {
                declaration
                    .parameters
                    .iter()
                    .map(|parameter| &parameter.name)
            })
            .chain(native.type_aliases.iter().map(|alias| &alias.name))
            .map(|name| (file.name_span(name), native_name(name)))
            .collect::<Vec<_>>();
        loop {
            let before = dependent.len();
            for span in &spans {
                let names = self
                    .referenced(*span)
                    .chain(declarations.iter().filter_map(|(name_span, name)| {
                        (span.0 <= name_span.0 && name_span.1 <= span.1).then_some(name.as_str())
                    }))
                    .collect::<Vec<_>>();
                if names.iter().any(|name| dependent.contains(name)) {
                    dependent.extend(names);
                }
            }
            if dependent.len() == before {
                break;
            }
        }
        for expression in &native.expressions {
            let native::ExprKind::Cast { target, .. } = expression.kind else {
                continue;
            };
            let target = file.expression_span(target)?;
            if spans
                .iter()
                .any(|span| span.0 <= target.0 && target.1 <= span.1)
                && self.referenced(target).any(|name| dependent.contains(name))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|member| member.name == name)
    }

    fn function(&self, name: &str) -> Option<&Function> {
        self.functions.iter().find(|function| function.name == name)
    }

    /// The interface-scope names that `span` refers to.
    fn referenced(&self, span: Span) -> impl Iterator<Item = &str> {
        self.references
            .iter()
            .filter(move |((start, end), _)| *start >= span.0 && *end <= span.1)
            .map(|(_, name)| name.as_str())
    }

    /// `functions` and every function they call, in declaration order.
    fn function_closure(&self, functions: &HashSet<String>) -> Vec<String> {
        let mut closure = functions.clone();
        let mut pending: Vec<String> = functions.iter().cloned().collect();
        while let Some(name) = pending.pop() {
            let Some(function) = self.function(&name) else {
                continue;
            };
            for span in self.spans_run_by(function) {
                for called in self.referenced(span) {
                    if self.function(called).is_some() && closure.insert(called.to_string()) {
                        pending.push(called.to_string());
                    }
                }
            }
        }
        self.functions
            .iter()
            .filter(|function| closure.contains(&function.name))
            .map(|function| function.name.clone())
            .collect()
    }

    /// The spans of parameter, constant and member declarations.
    fn declaration_spans(&self) -> Vec<Span> {
        let mut spans = Vec::new();
        for item in &self.items {
            match item {
                Item::Parameter(index) => {
                    let parameter = &self.parameters[*index];
                    spans.extend(parameter.data_type);
                    spans.extend(parameter.default);
                }
                Item::Constant { span, .. } => spans.push(*span),
                Item::Member(index) => {
                    let member = &self.members[*index];
                    spans.extend(member.data_type);
                    spans.extend(member.dimensions.iter().copied());
                }
                Item::Function | Item::Process(_) => {}
            }
        }
        spans
    }

    /// The functions that parameter, constant and member declarations call,
    /// which every expansion of the interface declares.
    fn declaration_functions(&self) -> HashSet<String> {
        self.declaration_spans()
            .into_iter()
            .flat_map(|span| self.referenced(span))
            .filter(|name| self.function(name).is_some())
            .map(str::to_string)
            .collect()
    }

    /// The members that parameter, constant and member declarations refer
    /// to.
    fn declaration_member_references(&self) -> impl Iterator<Item = &str> {
        self.declaration_spans()
            .into_iter()
            .flat_map(|span| self.referenced(span))
            .filter(|name| self.member(name).is_some())
    }

    /// The leaves driven by `block.var` (14.5, 14.16).
    fn clocking_targets<'a>(
        &'a self,
        block: &'a str,
        var: &'a str,
    ) -> impl Iterator<Item = String> + 'a {
        self.clocking_outputs
            .iter()
            .filter(move |(owner, name, _)| owner == block && name == var)
            .map(|(_, _, signal)| signal.clone())
    }

    /// The members that `functions` access: an output for a member one of
    /// them assigns, an input for one they only read.
    fn captured_members(&self, functions: &[String], file: &File<'_>) -> Captures {
        let mut captured = Captures::default();
        for function in functions.iter().filter_map(|name| self.function(name)) {
            for span in self.spans_run_by(function) {
                for ((start, end), name) in &self.references {
                    if *start < span.0 || *end > span.1 || self.member(name).is_none() {
                        continue;
                    }
                    // A covergroup writes nothing of the interface.
                    let written = span == function.span && self.lvalues.contains(start);
                    if let Some(signals) = self.clockings.get(name) {
                        // Waits and samples must refer to the owner's event
                        // and sampling state (14.13), even when only the
                        // task itself is imported by the modport (25.7).
                        for signal in signals {
                            captured
                                .members
                                .entry(signal.clone())
                                .or_insert(Direction::Input);
                        }
                        // A synchronous drive writes the selected signal,
                        // never the event or any other output of the block.
                        if written && let Some(var) = file.next_member((*start, *end)) {
                            for signal in self.clocking_targets(name, &var) {
                                captured.clocking_driven.insert(signal.clone());
                                captured.members.insert(signal, Direction::Output);
                            }
                        }
                        continue;
                    }
                    let direction = captured
                        .members
                        .entry(name.clone())
                        .or_insert(Direction::Input);
                    if written {
                        *direction = Direction::Output;
                    }
                }
            }
        }
        captured
    }

    /// The text that a call of `function` runs: the function, and the
    /// declarations of the covergroups whose `new` and `sample()` it may
    /// call, which evaluate the expressions of the covergroup (IEEE
    /// 1800-2023 19.3) in the scope of the interface. Those are the
    /// covergroups that the types of what it names may hold, followed
    /// through the text that declares each: a covergroup type, a type
    /// declaration (a structure, an array, another type declaration), and
    /// the data type of a member, for members and locals alike. The calls of
    /// other functions it passes handles to are in its closure (see
    /// [`Self::function_closure`]).
    fn spans_run_by(&self, function: &Function) -> Vec<Span> {
        let mut spans = vec![function.span];
        if self.covergroups.is_empty() {
            return spans;
        }
        let mut next = 0;
        while let Some(&span) = spans.get(next) {
            next += 1;
            let found = self
                .referenced(span)
                .filter_map(|name| {
                    self.covergroups
                        .get(name)
                        .or_else(|| self.types.get(name))
                        .or_else(|| {
                            self.member(name)
                                .and_then(|member| member.data_type.as_ref())
                        })
                })
                .copied()
                .collect::<Vec<_>>();
            for span in found {
                if !spans.contains(&span) {
                    spans.push(span);
                }
            }
        }
        spans
    }
}

/// An interface port of a module.
#[derive(Clone)]
struct InterfacePort {
    /// The interface, or `None` for a generic `interface` port.
    interface: Option<String>,
    modport: Option<String>,
    dimensions: Vec<Span>,
}

/// An interface type or a modport supplied by a connection. Different
/// views of a formal can expose different members and directions (25.5).
#[derive(Clone, Eq, PartialEq, Hash, Ord, PartialOrd)]
struct PortBinding {
    formal: String,
    interface: String,
    modport: Option<String>,
}

impl InterfacePort {
    fn binding(&self, formal: &str, interface: &str, actual: &Actual) -> Option<PortBinding> {
        let modport = actual.modport.as_ref().filter(|_| self.modport.is_none());
        (self.interface.is_none() || modport.is_some()).then(|| PortBinding {
            formal: formal.to_owned(),
            interface: interface.to_owned(),
            modport: modport.cloned(),
        })
    }

    fn selected_modport<'a>(
        &'a self,
        formal: &str,
        bindings: &'a [PortBinding],
    ) -> Option<&'a String> {
        self.modport.as_ref().or_else(|| {
            bindings
                .iter()
                .find(|b| b.formal == formal)?
                .modport
                .as_ref()
        })
    }
}

struct PortDecl {
    name: String,
    interface: Option<InterfacePort>,
    /// Whether the module may write the actual (`output`, `inout`, `ref`).
    writes: bool,
}

struct ModuleDecl {
    scope: crate::source_tree::ScopeHandle,
    name: String,
    file: usize,
    span: Span,
    ports: Vec<PortDecl>,
}

impl ModuleDecl {
    fn port(&self, name: &str) -> Option<&PortDecl> {
        self.ports.iter().find(|port| port.name == name)
    }

    fn has_generic_port(&self) -> bool {
        self.ports.iter().any(|port| {
            port.interface
                .as_ref()
                .is_some_and(|port| port.interface.is_none())
        })
    }

    fn has_interface_ports(&self) -> bool {
        self.ports.iter().any(|port| port.interface.is_some())
    }
}

/// What a module port of an interface type carries: the members in interface
/// declaration order and the functions it reaches.
#[derive(Clone)]
struct Expansion {
    members: Vec<(String, Direction)>,
    /// The functions to declare: the callable ones and those they and the
    /// declarations call.
    functions: Vec<String>,
    /// The functions the module may call, or `None` for all of them.
    callable: Option<HashSet<String>>,
    /// The members the module may access, or `None` for all of them. A
    /// modport port also carries the members that imported functions and
    /// declarations use.
    accessible: Option<HashMap<String, Direction>>,
    /// Direct member access by this module and its descendants, separate
    /// from storage used for clockvars and imported subroutines (25.5.5).
    direct: HashMap<String, Direction>,
    /// Synchronous drives and modport references update the owner's
    /// variable through every forwarding port (14.16, 25.5, 23.3.3.2).
    references: HashSet<String>,
    /// The members whose output direction comes from calling an interface
    /// function, directly or through a child, rather than from a direct
    /// write. A call counts wherever it appears, as a call in an
    /// `always_comb` under a run-time condition already does, so a call
    /// inside a generate construct, a function or a task drives the member
    /// (IEEE 1800-2023 25.7).
    call_driven: HashSet<String>,
}

impl Expansion {
    fn inherit_uses(&self, direct: &mut HashMap<String, Direction>, functions: &mut Vec<String>) {
        // A forwarding port must also carry static storage for calls
        // made by its descendants. The modport's imports still determine
        // which names its own user may call.
        for function in &self.functions {
            if !functions.contains(function) {
                functions.push(function.clone());
            }
        }
        for (member, &direction) in &self.direct {
            if direction == Direction::Output {
                direct.insert(member.clone(), direction);
            } else {
                direct.entry(member.clone()).or_insert(direction);
            }
        }
    }

    /// A writable connection for p.cb.q does not grant the child direct
    /// write access to p.q. Check direct reads against the view as well.
    fn connection_direction(&self, child: &Self, member: &str) -> Option<Direction> {
        if let Some(listed) = &self.accessible
            && let Some(access) = child.direct.get(member)
        {
            let direction = *listed.get(member)?;
            if *access == Direction::Output {
                return Some(direction);
            }
        }
        self.members
            .iter()
            .find(|(name, _)| name == member)
            .map(|(_, direction)| *direction)
    }
}

/// The interface a port connection binds and how it names it.
struct Actual {
    handle: String,
    /// The span of the element selects after the handle name.
    selects: Option<Span>,
    /// A modport named in the connection (`h.mp`).
    modport: Option<String>,
}

/// An interface known inside a module: an instance or a port.
#[derive(Clone)]
struct Handle {
    declaration: Option<BodyId>,
    interface: String,
    /// The expansion of a port; `None` for an instance, which has every member.
    port: Option<Expansion>,
    arrayed: bool,
}

/// The interface handles of a module, by name and declaring scope: the
/// module or a generate block.
#[derive(Default)]
struct Handles {
    by_name: HashMap<String, Vec<(Span, Handle)>>,
}

impl Handles {
    fn insert(&mut self, name: String, scope: Span, handle: Handle) {
        self.by_name.entry(name).or_default().push((scope, handle));
    }

    /// The handle `name` refers to at `span`: the one of the innermost
    /// scope around it.
    fn at(&self, name: &str, span: Span) -> Option<&Handle> {
        self.by_name
            .get(name)?
            .iter()
            .filter(|(scope, _)| scope.0 <= span.0 && span.1 <= scope.1)
            .min_by_key(|(scope, _)| scope.1 - scope.0)
            .map(|(_, handle)| handle)
    }
}

/// A child instantiation found in a module body: its module, the formal
/// interface port and the name of the handle connected to it.
struct ChildBinding {
    module: String,
    formal: String,
    handle: String,
    context: Context,
    /// Generic interfaces and modports supplied by the connections, sorted.
    bindings: Vec<PortBinding>,
}

/// A module, its port, the interface bound to it and the bindings of the
/// module's ports, including this port's selected modport.
type ExpansionKey = (String, String, String, Vec<PortBinding>);

struct Design<'a> {
    files: &'a [File<'a>],
    interfaces: HashMap<String, InterfaceDecl>,
    modules: HashMap<String, ModuleDecl>,
    /// The ports of the interfaces with ports that are not among
    /// `interfaces`, which a module instantiates as it does a module: the
    /// directions of their ports tell what a connection to them writes
    /// (IEEE 1800-2023 25.3).
    port_interfaces: HashMap<String, ModuleDecl>,
    /// The ports of every subroutine declared or imported, by name.
    subroutines: HashMap<String, Vec<(Scope, usize, SubroutinePorts)>>,
}

/// The interface port expansions a plan computes, each once.
#[derive(Default)]
struct Expansions {
    done: HashMap<ExpansionKey, Expansion>,
    /// The expansions being computed, to reject a recursive instantiation.
    expanding: HashSet<ExpansionKey>,
}

impl<'a> Design<'a> {
    fn collect(files: &'a [File<'a>]) -> Result<Self, AnalyzerError> {
        Self::collect_selected(files, None)
    }

    fn collect_selected(
        files: &'a [File<'a>],
        selected: Option<&HashSet<String>>,
    ) -> Converted<Self> {
        let mut interface_names = HashSet::default();
        let mut programs = HashSet::default();
        for file in files {
            for (_, unit) in roots(&file.syntax_tree)? {
                match unit.kind {
                    native::UnitKind::Interface => {
                        interface_names.insert(native_name(&unit.name));
                    }
                    native::UnitKind::Program => {
                        programs.insert(file.syntax_tree.module_key(unit).to_owned());
                    }
                    _ => {}
                }
            }
        }
        let mut interfaces = HashMap::default();
        let mut port_children = HashSet::default();
        for (index, file) in files.iter().enumerate() {
            for (handle, unit) in roots(&file.syntax_tree)? {
                if matches!(
                    unit.kind,
                    native::UnitKind::Program | native::UnitKind::Interface
                ) && unit.ports.iter().any(|port| {
                    interface_port_type(port, file.syntax_tree.declarations(), &|name| {
                        interface_names.contains(name)
                    })
                    .is_some()
                }) {
                    port_children.insert(file.syntax_tree.module_key(unit).to_owned());
                }
                if unit.kind != native::UnitKind::Interface {
                    continue;
                }
                let name = native_name(&unit.name);
                if selected.is_some_and(|selected| !selected.contains(&name)) {
                    continue;
                }
                if unit.port_style != native::PortStyle::Ansi {
                    return Err(unsupported("non-ANSI interface declarations"));
                }
                let interface =
                    InterfaceDecl::collect(handle, index, file, &interface_names, &programs)?;
                if interfaces.insert(name.clone(), interface).is_some() {
                    return Err(AnalyzerError::DuplicateModule { name });
                }
            }
        }
        let mut modules = HashMap::default();
        let mut port_interfaces = HashMap::default();
        let mut subroutines: HashMap<String, Vec<(Scope, usize, SubroutinePorts)>> =
            HashMap::default();
        if !interfaces.is_empty() {
            for (index, file) in files.iter().enumerate() {
                let native = file.syntax_tree.declarations();
                let scopes = Scope::collect(file)?;
                for (handle, unit) in roots(&file.syntax_tree)? {
                    if unit.kind.is_module_like() && unit.port_style == native::PortStyle::Ansi {
                        let module = ModuleDecl::collect(handle, index, file, &|name| {
                            interfaces.contains_key(name)
                        })?;
                        if interfaces.contains_key(&module.name) {
                            return Err(AnalyzerError::DuplicateModule { name: module.name });
                        }
                        modules.insert(module.name.clone(), module);
                    } else if unit.kind == native::UnitKind::Interface
                        && unit.port_style == native::PortStyle::Ansi
                    {
                        // A portless interface may itself connect interface
                        // handles to a program or to a forwarding interface.
                        let connects = !port_children.is_empty()
                            && body_items(unit, native)?.into_iter().any(|id| {
                                let native::BodyItemKind::Instance(instance) =
                                    native.body_item(id).kind
                                else {
                                    return false;
                                };
                                port_children.contains(
                                    file.syntax_tree
                                        .instantiated_key(native.instantiation(instance)),
                                )
                            });
                        if !connects && unit.ports.is_empty() {
                            continue;
                        }
                        let Ok(interface) = ModuleDecl::collect(handle, index, file, &|name| {
                            interfaces.contains_key(name)
                        }) else {
                            continue;
                        };
                        if connects || interface.has_interface_ports() {
                            modules.insert(interface.name.clone(), interface);
                        } else if !interfaces.contains_key(&interface.name) {
                            port_interfaces.insert(interface.name.clone(), interface);
                        }
                    }
                }
                for subroutine in &native.subroutines {
                    let scope = Scope::of(file.span(subroutine.tokens)?, &scopes);
                    subroutines
                        .entry(native_name(&subroutine.name))
                        .or_default()
                        .push((scope, index, subroutine_ports(subroutine)));
                }
                for declaration in &native.dpi_declarations {
                    if !declaration.import {
                        continue;
                    }
                    let scope = Scope::of(file.span(declaration.tokens)?, &scopes);
                    let mut inherited = false;
                    let ports = declaration
                        .ports
                        .iter()
                        .map(|port| {
                            if let Some(direction) = port.direction {
                                inherited = direction != native::Direction::Input
                                    && !(direction == native::Direction::Ref && port.constant);
                            }
                            (port.name.as_ref().map(native_name), inherited)
                        })
                        .collect();
                    subroutines
                        .entry(native_name(&declaration.name))
                        .or_default()
                        .push((scope, index, ports));
                }
            }
        }
        for (index, file) in files.iter().enumerate() {
            if !interfaces.values().any(|interface| interface.file == index) {
                continue;
            }
            let unit_imports = unit_imports(file)?;
            for interface in interfaces
                .values_mut()
                .filter(|interface| interface.file == index)
            {
                let preceding = unit_imports
                    .iter()
                    .filter(|(span, _)| span.1 <= interface.start)
                    .map(|(span, imports)| Item::Constant {
                        span: *span,
                        header: HeaderForm::Import {
                            imports: imports.clone(),
                        },
                    })
                    .collect::<Vec<_>>();
                interface.items.splice(0..0, preceding);
            }
        }
        for interface in interfaces.values_mut() {
            let file = &files[interface.file];
            let native = file.syntax_tree.declarations();
            let unit = interface
                .scope
                .unit(native)
                .ok_or_else(|| unsupported("missing native interface scope"))?;
            let outer = interface
                .items
                .iter()
                .flat_map(|item| match item {
                    Item::Constant {
                        header: HeaderForm::Import { imports },
                        ..
                    } => imports.clone(),
                    _ => Vec::new(),
                })
                .collect::<Vec<_>>();
            let scoped = scoped_imports(interface.scope, file)?;
            for expression in &native.expressions {
                if unit.tokens.start <= expression.tokens.start
                    && expression.tokens.end <= unit.tokens.end
                    && matches!(expression.kind, native::ExprKind::Call { .. })
                {
                    let span = file.span(expression.tokens)?;
                    written_arguments(
                        expression,
                        &Scope::Interface(interface.name.clone()),
                        &|_| None,
                        file,
                        interface.file,
                        &subroutines,
                        &visible_imports(&outer, &scoped, span),
                        &mut interface.lvalues,
                    )?;
                }
            }
        }
        Ok(Self {
            files,
            interfaces,
            modules,
            port_interfaces,
            subroutines,
        })
    }

    fn interface(&self, name: &str) -> Result<&InterfaceDecl, AnalyzerError> {
        self.interfaces
            .get(name)
            .ok_or_else(|| unsupported(format!("unknown interface `{name}`")))
    }

    /// One module boundary, possibly below named generate blocks. Do
    /// not choose between conditional alternatives of different types.
    fn child_module(&self, parent: &ModuleDecl, path: &[String]) -> Option<(&ModuleDecl, usize)> {
        let native = self.files[parent.file].syntax_tree.declarations();
        let unit = self.module_unit(parent).ok()?;
        let mut found = None;
        let mut pending = unit.items.iter().map(|&id| (id, 0)).collect::<Vec<_>>();
        while let Some((id, at)) = pending.pop() {
            let Some(component) = path.get(at) else {
                continue;
            };
            use native::BodyItemKind as Item;
            match &native.body_item(id).kind {
                Item::Instance(id) => {
                    let decl = native.instantiation(*id);
                    if decl
                        .instances
                        .iter()
                        .any(|instance| native_name(&instance.name) == *component)
                    {
                        let target = (
                            self.files[parent.file]
                                .syntax_tree
                                .instantiated_key(decl)
                                .to_owned(),
                            at + 1,
                        );
                        if found.as_ref().is_some_and(|previous| previous != &target) {
                            return None;
                        }
                        found = Some(target);
                    }
                }
                Item::Block {
                    leading_label,
                    label,
                    items,
                    ..
                } if label
                    .as_ref()
                    .or(leading_label.as_ref())
                    .is_some_and(|name| native_name(name) == *component) =>
                {
                    pending.extend(items.iter().map(|&id| (id, at + 1)));
                }
                Item::Region(items) => pending.extend(items.iter().map(|&id| (id, at))),
                Item::Conditional {
                    then_body,
                    otherwise,
                    ..
                } => {
                    pending.push((*then_body, at));
                    pending.extend(otherwise.iter().map(|&id| (id, at)));
                }
                Item::Case { arms, .. } => pending.extend(arms.iter().map(|arm| (arm.body, at))),
                Item::Loop { body, .. } => pending.push((*body, at)),
                _ => {}
            }
        }
        let (target, consumed) = found?;
        Some((self.modules.get(&target)?, consumed))
    }

    /// Module instances reachable from roots with known interface
    /// types. An unbound generic parent does not suppress the standalone
    /// plan of a typed child.
    fn instantiated_modules<'n>(
        &self,
        roots: impl Iterator<Item = &'n str>,
    ) -> Converted<HashSet<&str>> {
        let mut pending = roots
            .filter_map(|name| self.modules.get(name))
            .collect::<Vec<_>>();
        let mut visited = HashSet::default();
        let mut instantiated = HashSet::default();
        while let Some(module) = pending.pop() {
            if !visited.insert(module.name.as_str()) {
                continue;
            }
            let native = self.files[module.file].syntax_tree.declarations();
            for id in body_items(self.module_unit(module)?, native)? {
                if let native::BodyItemKind::Instance(instance) = native.body_item(id).kind
                    && let Some(child) = self.modules.get(
                        self.files[module.file]
                            .syntax_tree
                            .instantiated_key(native.instantiation(instance)),
                    )
                    && child.has_interface_ports()
                    && instantiated.insert(child.name.as_str())
                    && child.has_generic_port()
                {
                    pending.push(child);
                }
            }
        }
        Ok(instantiated)
    }

    fn module_unit(&self, module: &ModuleDecl) -> Converted<&'a native::Unit> {
        module
            .scope
            .unit(self.files[module.file].syntax_tree.declarations())
            .ok_or_else(|| unsupported("missing native module scope"))
    }

    fn expansion(
        &self,
        expansions: &mut Expansions,
        module: &str,
        port: &str,
        interface: &str,
        bindings: &[PortBinding],
    ) -> Result<Expansion, AnalyzerError> {
        let key = (
            module.to_string(),
            port.to_string(),
            interface.to_string(),
            bindings.to_vec(),
        );
        if let Some(expansion) = expansions.done.get(&key) {
            return Ok(expansion.clone());
        }
        if !expansions.expanding.insert(key.clone()) {
            return Err(unsupported(format!(
                "recursive instantiation through interface port `{port}` of module `{module}`"
            )));
        }
        let expansion = self.compute_expansion(expansions, module, port, interface, bindings);
        expansions.expanding.remove(&key);
        let expansion = expansion?;
        expansions.done.insert(key, expansion.clone());
        Ok(expansion)
    }

    fn compute_expansion(
        &self,
        expansions: &mut Expansions,
        module_name: &str,
        port_name: &str,
        interface_name: &str,
        bindings: &[PortBinding],
    ) -> Result<Expansion, AnalyzerError> {
        let module = &self.modules[module_name];
        let port = module
            .port(port_name)
            .and_then(|port| port.interface.clone())
            .ok_or_else(|| {
                unsupported(format!(
                    "module `{module_name}` has no interface port `{port_name}`"
                ))
            })?;
        let uses = self.module_uses(module_name, (port_name, interface_name), bindings)?;
        let interface = self.interface(interface_name)?;
        // A port declares the interface's parameters, constants and types in
        // the module header, before the member ports they would refer to.
        if let Some(member) = interface.declaration_member_references().next() {
            return Err(unsupported(format!(
                "reference to member `{member}` in a declaration of interface `{interface_name}`, which port `{port_name}` of module `{module_name}` carries"
            )));
        }
        // The directions do not depend on generate conditions, loop bounds
        // or which subroutines are called, which are not evaluated here, so
        // a direct write that depends on them needs a modport. A write
        // through a called interface function counts wherever the call is,
        // as it already does under a run-time condition.
        let modport = port.selected_modport(port_name, bindings);
        let through = match modport {
            Some(modport) => format!(" through its port `{port_name}` of modport `{modport}`"),
            None => format!(", whose port `{port_name}` has no modport"),
        };
        let conditional_write = |member: &str, context: Context| {
            unsupported(format!(
                "write of `{port_name}.{member}` {} of module `{module_name}`{through}",
                context.description()
            ))
        };
        let mut direct: HashMap<_, _> = uses
            .references
            .iter()
            .filter(|(handle, member, _)| handle == port_name && interface.member(member).is_some())
            .map(|(_, member, _)| (member.clone(), Direction::Input))
            .collect();
        for (handle, member, context) in &uses.writes {
            if handle == port_name && *context != Context::UnknownPort {
                direct.insert(member.clone(), Direction::Output);
            }
        }
        let mut references: HashSet<_> = uses
            .clocking_drives
            .iter()
            .filter(|(handle, _, _)| handle == port_name)
            .map(|(_, member, _)| member.clone())
            .collect();
        if let Some(modport) = modport {
            let items = interface.modports.get(modport).ok_or_else(|| {
                unsupported(format!(
                    "interface `{interface_name}` has no modport `{modport}`"
                ))
            })?;
            let mut listed: HashMap<String, Direction> = HashMap::default();
            let mut imports = HashSet::default();
            for item in items {
                match item {
                    ModportItem::Member(direction, member) => {
                        // Direct access follows the declared direction, even
                        // if a clockvar can drive the same signal (25.5.5).
                        if *direction == Direction::Input
                            && direct.get(member) == Some(&Direction::Output)
                        {
                            return Err(AnalyzerError::InputModportAssignment {
                                member: member.clone(),
                                target: format!("{interface_name}.{modport}"),
                            });
                        }
                        listed.insert(member.clone(), *direction);
                    }
                    ModportItem::Ref(member) => {
                        listed.insert(member.clone(), Direction::Output);
                        references.insert(member.clone());
                    }
                    ModportItem::Clocking(block) => {
                        listed.insert(block.clone(), Direction::Input);
                    }
                    ModportItem::Import(function) => {
                        imports.insert(function.clone());
                    }
                }
            }
            let accessible = listed.clone();
            // A clocking modport grants access to cb, not to its underlying
            // signals (25.5.5). Carry the samples and marker from the owner.
            // The block's outputs need a connection back to the instance
            // when driven. Its ordering counters are shared references.
            for item in items {
                let ModportItem::Clocking(block) = item else {
                    continue;
                };
                for member in &interface.clockings[block] {
                    listed.entry(member.clone()).or_insert(Direction::Input);
                }
                for (owner, _, signal) in &interface.clocking_outputs {
                    if owner == block {
                        listed.insert(signal.clone(), Direction::Output);
                    }
                }
            }
            // An imported function runs in the interface scope, so the
            // members it accesses pass through the port whatever the modport
            // lists, but only when the module or a child calls it.
            let imported = interface.captured_members(
                &interface.function_closure(&imports),
                &self.files[interface.file],
            );
            let mut called = interface.declaration_functions();
            for (handle, item, _) in &uses.references {
                if handle != port_name || !imports.contains(item) {
                    continue;
                }
                called.insert(item.clone());
            }
            // An `output` of the modport lets the module drive the member;
            // only a module that does is a driver of it (25.5). Several
            // modports of one interface may list a member as an output
            // that one of the modules connected through them assigns.
            let mut driven: HashSet<String> = uses
                .writes
                .iter()
                .chain(&uses.clocking_drives)
                .filter(|(handle, _, _)| handle == port_name)
                .map(|(_, member, _)| member.clone())
                .collect();
            let mut functions = interface.function_closure(&called);
            let mut call_driven = HashSet::default();
            let captured = interface.captured_members(&functions, &self.files[interface.file]);
            references.extend(captured.clocking_driven);
            for (member, direction) in captured.members {
                let listed = listed.entry(member.clone()).or_insert(direction);
                if direction == Direction::Output {
                    *listed = Direction::Output;
                    driven.insert(member.clone());
                    call_driven.insert(member);
                }
            }
            for child in uses
                .children
                .iter()
                .filter(|child| child.handle == port_name)
            {
                let child_expansion = self.expansion(
                    expansions,
                    &child.module,
                    &child.formal,
                    interface_name,
                    &child.bindings,
                )?;
                child_expansion.inherit_uses(&mut direct, &mut functions);
                references.extend(child_expansion.references);
                for (member, direction) in child_expansion.members {
                    if direction == Direction::Output {
                        driven.insert(member.clone());
                        if child_expansion.call_driven.contains(&member) {
                            call_driven.insert(member.clone());
                        }
                    }
                    let Some(access) = imported.members.get(&member) else {
                        continue;
                    };
                    if direction == Direction::Output
                        && *access == Direction::Output
                        && listed.get(&member) != Some(&Direction::Output)
                    {
                        if child.context != Context::Module
                            && !child_expansion.call_driven.contains(&member)
                        {
                            return Err(conditional_write(&member, child.context));
                        }
                        listed.insert(member, Direction::Output);
                    } else {
                        listed.entry(member).or_insert(Direction::Input);
                    }
                }
            }
            return Ok(Expansion {
                members: interface
                    .members
                    .iter()
                    .filter_map(|member| {
                        listed.get(&member.name).map(|direction| {
                            let direction = if driven.contains(&member.name) {
                                *direction
                            } else {
                                Direction::Input
                            };
                            (member.name.clone(), direction)
                        })
                    })
                    .collect(),
                functions,
                callable: Some(imports),
                accessible: Some(accessible),
                direct,
                references,
                call_driven,
            });
        }
        // Without a modport every member is reachable. A member the module or
        // a child writes is an output.
        let mut written: HashSet<String> = HashSet::default();
        for (handle, member, context) in uses.writes.iter().chain(&uses.clocking_drives) {
            if handle == port_name && interface.member(member).is_some() {
                if *context != Context::Module {
                    return Err(conditional_write(member, *context));
                }
                written.insert(member.clone());
            }
        }
        let mut called = interface.declaration_functions();
        let mut call_driven = HashSet::default();
        for (handle, item, _) in &uses.references {
            if handle != port_name || interface.function(item).is_none() {
                continue;
            }
            let closure = interface.function_closure(&HashSet::from_iter([item.clone()]));
            let captured = interface.captured_members(&closure, &self.files[interface.file]);
            references.extend(captured.clocking_driven);
            for (member, direction) in captured.members {
                if direction == Direction::Output {
                    written.insert(member.clone());
                    call_driven.insert(member);
                }
            }
            called.insert(item.clone());
        }
        let mut functions = interface.function_closure(&called);
        let member_names: Vec<String> = interface
            .members
            .iter()
            .map(|member| member.name.clone())
            .collect();
        for child in uses
            .children
            .iter()
            .filter(|child| child.handle == port_name)
        {
            let child_expansion = self.expansion(
                expansions,
                &child.module,
                &child.formal,
                interface_name,
                &child.bindings,
            )?;
            child_expansion.inherit_uses(&mut direct, &mut functions);
            references.extend(child_expansion.references);
            for (member, direction) in child_expansion.members {
                if direction == Direction::Output {
                    if child.context != Context::Module
                        && !child_expansion.call_driven.contains(&member)
                    {
                        return Err(conditional_write(&member, child.context));
                    }
                    written.insert(member.clone());
                    if child_expansion.call_driven.contains(&member) {
                        call_driven.insert(member);
                    }
                }
            }
        }
        Ok(Expansion {
            members: member_names
                .into_iter()
                .map(|member| {
                    let direction = if written.contains(&member) {
                        Direction::Output
                    } else {
                        Direction::Input
                    };
                    (member, direction)
                })
                .collect(),
            functions,
            callable: None,
            accessible: None,
            direct,
            references,
            call_driven,
        })
    }

    /// The interface accesses of a module body, by handle name. `bound`
    /// names a port and the interface it is bound to.
    fn module_uses(
        &self,
        module_name: &str,
        bound: (&str, &str),
        bindings: &[PortBinding],
    ) -> Converted<ModuleUses> {
        let module = &self.modules[module_name];
        let file = &self.files[module.file];
        let native = file.syntax_tree.declarations();
        let unit = self.module_unit(module)?;
        let items = body_items(unit, native)?;
        let blocks = block_spans(unit, file)?;
        let mut uses = ModuleUses::default();
        let mut handle_interfaces: HashMap<String, Option<String>> = HashMap::default();
        for port in &module.ports {
            if let Some(interface) = &port.interface {
                let interface = match &interface.interface {
                    None if port.name == bound.0 => Some(bound.1.to_string()),
                    None => bindings
                        .iter()
                        .find(|binding| binding.formal == port.name)
                        .map(|binding| binding.interface.clone()),
                    interface => interface.clone(),
                };
                handle_interfaces.insert(port.name.clone(), interface);
            }
        }
        let mut instances = Vec::new();
        for id in &items {
            let native::BodyItemKind::Instance(instance) = native.body_item(*id).kind else {
                continue;
            };
            let declaration = native.instantiation(instance);
            let type_name = file.syntax_tree.instantiated_key(declaration).to_owned();
            if !self.interfaces.contains_key(&type_name) {
                continue;
            }
            let span = file.span(declaration.tokens)?;
            let scope = blocks
                .iter()
                .filter(|block| block.0 <= span.0 && span.1 <= block.1)
                .min_by_key(|block| block.1 - block.0)
                .copied()
                .unwrap_or(module.span);
            for instance in &declaration.instances {
                instances.push((native_name(&instance.name), scope, type_name.clone()));
            }
        }
        let instance_at = |handle: &str, span: Span| {
            instances
                .iter()
                .filter(|(instance, scope, _)| {
                    instance == handle && scope.0 <= span.0 && span.1 <= scope.1
                })
                .min_by_key(|(_, scope, _)| scope.1 - scope.0)
                .map(|(_, _, interface)| interface.clone())
        };
        let interface_at = |handle: &str, span: Span| {
            instance_at(handle, span).or_else(|| handle_interfaces.get(handle).cloned().flatten())
        };
        let is_port = |handle: &str, span: Span| instance_at(handle, span).is_none();
        let outer = unit_imports(file)?
            .into_iter()
            .filter(|(span, _)| span.1 <= module.span.0)
            .flat_map(|(_, imports)| imports)
            .collect::<Vec<_>>();
        let scoped = scoped_imports(module.scope, file)?;
        let mut lvalues = HashSet::default();
        let mut generates = Vec::new();
        let callbacks = callback_bodies(self, module, file, unit)?;
        let mut subroutines = Vec::new();
        for id in &items {
            let item = native.body_item(*id);
            match item.kind {
                // A callback can drive the port without any SV call site.
                native::BodyItemKind::Subroutine(_) if !callbacks.contains(id) => {
                    subroutines.push(file.span(item.tokens)?);
                }
                native::BodyItemKind::Conditional { .. }
                | native::BodyItemKind::Case { .. }
                | native::BodyItemKind::Loop { .. } => generates.push(file.span(item.tokens)?),
                _ => {}
            }
        }
        for expression in &native.expressions {
            if unit.tokens.start <= expression.tokens.start
                && expression.tokens.end <= unit.tokens.end
            {
                if matches!(expression.kind, native::ExprKind::Call { .. }) {
                    let span = file.span(expression.tokens)?;
                    written_arguments(
                        expression,
                        &Scope::Module(module_name.to_string()),
                        &|handle| interface_at(handle, span),
                        file,
                        module.file,
                        &self.subroutines,
                        &visible_imports(&outer, &scoped, span),
                        &mut lvalues,
                    )?;
                }
                if let Some(destination) = readmem_destination(expression, file)? {
                    written_expression(destination, file, &mut lvalues);
                }
                if let native::ExprKind::Unary {
                    operator,
                    expression,
                    ..
                } = &expression.kind
                    && matches!(operator.as_str(), "++" | "--")
                {
                    written_expression(*expression, file, &mut lvalues);
                }
            }
        }
        for statement in &native.statements {
            if unit.tokens.start <= statement.tokens.start
                && statement.tokens.end <= unit.tokens.end
                && let native::StatementKind::Assignment { left, .. } = statement.kind
            {
                written_expression(left, file, &mut lvalues);
            }
        }
        for assign in &native.assign_statements {
            if unit.tokens.start <= assign.tokens.start && assign.tokens.end <= unit.tokens.end {
                for assignment in &assign.assignments {
                    written_expression(assignment.left, file, &mut lvalues);
                }
            }
        }
        let context = |span| Context::of(span, &generates, &subroutines);
        let mut unknown = HashSet::default();
        for id in &items {
            let native::BodyItemKind::Instance(instance) = native.body_item(*id).kind else {
                continue;
            };
            let instantiation = native.instantiation(instance);
            let child_name = file.syntax_tree.instantiated_key(instantiation).to_owned();
            if self.interfaces.contains_key(&child_name) && !self.modules.contains_key(&child_name)
            {
                continue;
            }
            let port_interface = self.port_interfaces.get(&child_name);
            let Some(child) = self.modules.get(&child_name).or(port_interface) else {
                for instance in &instantiation.instances {
                    for connection in &instance.connections {
                        let actual = match connection.kind {
                            native::InstanceConnectionKind::Ordered(actual) => actual,
                            native::InstanceConnectionKind::Named {
                                value: native::ConnectionValue::Expression(actual),
                                ..
                            } => Some(actual),
                            _ => None,
                        };
                        if let Some(actual) = actual {
                            let mut pending = vec![actual];
                            let mut seen = HashSet::default();
                            while let Some(id) = pending.pop() {
                                if !seen.insert(id) {
                                    continue;
                                }
                                unknown.extend(file.local_start(native.expression(id).tokens));
                                pending.extend(parameters::skipped::children(id, native));
                            }
                        }
                    }
                }
                continue;
            };
            let instance_context = context(file.span(instantiation.tokens)?);
            for instance in &instantiation.instances {
                let actuals = connections(instance, child, file, child.has_interface_ports())?;
                let mut bindings = Vec::new();
                for (formal, actual) in &actuals {
                    if let Some(port) = child.port(formal).and_then(|p| p.interface.as_ref())
                        && let Some((actual, span)) = actual.interface_actual(formal, file)?
                        && let Some(interface) = interface_at(&actual.handle, span)
                        && let Some(binding) = port.binding(formal, &interface, &actual)
                    {
                        bindings.push(binding);
                    }
                }
                bindings.sort();
                for (formal, actual) in actuals {
                    let Some(port) = child.port(&formal) else {
                        continue;
                    };
                    if port.interface.is_none() {
                        if port.writes
                            && let Connection::Explicit(Some(expression)) = actual
                        {
                            written_expression(expression, file, &mut lvalues);
                        }
                    } else if let Some((actual, span)) = actual.interface_actual(&formal, file)?
                        && is_port(&actual.handle, span)
                    {
                        uses.children.push(ChildBinding {
                            module: child_name.clone(),
                            formal,
                            handle: actual.handle,
                            context: instance_context,
                            bindings: bindings.clone(),
                        });
                    }
                }
            }
        }
        let ports = module
            .ports
            .iter()
            .filter(|port| port.interface.is_some())
            .map(|port| port.name.as_str())
            .collect::<HashSet<_>>();
        for reference in file.handle_references(module.span, |name| ports.contains(name)) {
            if !is_port(&reference.handle, reference.span) {
                continue;
            }
            if let Some((item, span)) = reference.item {
                let context = context(reference.span);
                if unknown.contains(&reference.span.0) {
                    uses.writes.push((
                        reference.handle.clone(),
                        item.clone(),
                        Context::UnknownPort,
                    ));
                }
                if lvalues.contains(&reference.span.0) {
                    // p.cb.x writes the clocking signal x, not the event cb.
                    if let Some(interface) = interface_at(&reference.handle, reference.span)
                        && let Some(declaration) = self.interfaces.get(&interface)
                        && declaration.clockings.contains_key(&item)
                        && let Some(var) = file.next_member(span)
                    {
                        for target in declaration.clocking_targets(&item, &var) {
                            uses.clocking_drives
                                .push((reference.handle.clone(), target, context));
                        }
                    } else {
                        uses.writes
                            .push((reference.handle.clone(), item.clone(), context));
                    }
                }
                uses.references.push((reference.handle, item, context));
            }
        }
        Ok(uses)
    }
}

fn declared_names(unit: &native::Unit, file: &File<'_>) -> Converted<Vec<String>> {
    let native = file.syntax_tree.declarations();
    let mut names = Vec::new();
    let mut statements = Vec::new();
    names.extend(
        unit.parameters
            .iter()
            .flatten()
            .map(|parameter| native_name(&parameter.name)),
    );
    for id in body_items(unit, native)? {
        let item = native.body_item(id);
        names.extend(imports::item_names(id, &file.syntax_tree));
        match &item.kind {
            native::BodyItemKind::Subroutine(id) => {
                let sub = native.subroutine(*id);
                names.extend(
                    sub.ports
                        .iter()
                        .flatten()
                        .chain(sub.port_declarations.iter().flat_map(|group| &group.ports))
                        .filter_map(|port| port.name.as_ref().map(native_name)),
                );
                statements.extend(&sub.authored_statements);
            }
            native::BodyItemKind::Procedure(id) => {
                statements.extend(&native.procedure(*id).authored_statements)
            }
            native::BodyItemKind::Loop { variable, .. } => names.push(native_name(variable)),
            native::BodyItemKind::Unconverted { category, .. } if category == "genvar" => names
                .extend(
                    native
                        .token_slice()
                        .range(item.tokens.range())
                        .filter(|token| token.text != "genvar")
                        .filter_map(|token| token.identifier().map(normalize_identifier)),
                ),
            _ => {}
        }
    }
    let mut seen = HashSet::default();
    while let Some(id) = statements.pop() {
        if !seen.insert(id) {
            continue;
        }
        let statement = native.statement(id);
        names.extend(statement_declarations(&statement.kind, native).map(native_name));
        statements.extend(statement.kind.children());
    }
    Ok(names)
}

/// The names a statement declares in the scope that holds it, each where
/// its declarator names it: a local declaration's, or the variables a `for`
/// loop header declares, which are the loop's.
fn statement_declarations<'a>(
    statement: &'a native::StatementKind,
    native: &'a native::Declarations,
) -> Box<dyn Iterator<Item = &'a native::Name> + 'a> {
    match statement {
        native::StatementKind::Declaration(declaration) => match declaration {
            native::LocalDeclaration::Variables(decl)
            | native::LocalDeclaration::Constructed(decl) => {
                Box::new(decl.variables.iter().map(|variable| &variable.name))
            }
            native::LocalDeclaration::Parameters(id) => Box::new(
                native
                    .parameter_declaration(*id)
                    .parameters
                    .iter()
                    .map(|parameter| &parameter.name),
            ),
            native::LocalDeclaration::TypeAlias(id) => {
                Box::new(std::iter::once(&native.type_alias(*id).name))
            }
            _ => Box::new(std::iter::empty()),
        },
        native::StatementKind::Loop {
            kind: native::LoopSyntax::For(header),
            ..
        } => match &header.initialization {
            Some(native::ForInitialization::Declarations(decls)) => Box::new(
                decls
                    .iter()
                    .flat_map(|decl| &decl.variables)
                    .map(|variable| &variable.name),
            ),
            _ => Box::new(std::iter::empty()),
        },
        _ => Box::new(std::iter::empty()),
    }
}

/// The procedural scopes of a design element: its subroutines, and the
/// blocks and loops of their bodies and of its processes, with the names
/// declared in each.
struct ProceduralScopes {
    /// The declarations of each name.
    declarations: HashMap<String, Vec<ScopedDeclaration>>,
}

/// A declaration of a name in a procedural scope.
struct ScopedDeclaration {
    /// The span of the scope.
    scope: Span,
    /// Where the declaration starts: the name hides the interface item from
    /// there to the end of the scope.
    from: usize,
    /// Whether [`declared_names`] lists it; it does not list foreach loop
    /// variables.
    listed: bool,
}

impl ProceduralScopes {
    fn collect(unit: &native::Unit, file: &File<'_>) -> Converted<Self> {
        let native = file.syntax_tree.declarations();
        let mut scopes = Self {
            declarations: HashMap::default(),
        };
        for id in body_items(unit, native)? {
            match &native.body_item(id).kind {
                native::BodyItemKind::Subroutine(id) => {
                    let subroutine = native.subroutine(*id);
                    let scope = file.span(subroutine.tokens)?;
                    for name in subroutine
                        .ports
                        .iter()
                        .flatten()
                        .chain(
                            subroutine
                                .port_declarations
                                .iter()
                                .flat_map(|group| &group.ports),
                        )
                        .filter_map(|port| port.name.as_ref())
                    {
                        // A formal hides from its own declaration on: the
                        // defaults of the formals before it do not see it.
                        let from = file.name_span(name).0;
                        scopes.declare(native_name(name), scope, from, true);
                    }
                    // The authored statements hold every statement of the
                    // body; its lexical roots are those no other one holds.
                    let nested = subroutine
                        .authored_statements
                        .iter()
                        .flat_map(|id| native.statement(*id).kind.children())
                        .collect::<HashSet<_>>();
                    for statement in &subroutine.authored_statements {
                        if !nested.contains(statement) {
                            scopes.statements(*statement, Some(scope), file)?;
                        }
                    }
                }
                native::BodyItemKind::Procedure(id) => {
                    scopes.statements(native.procedure(*id).body, None, file)?;
                }
                _ => {}
            }
        }
        Ok(scopes)
    }

    fn declare(&mut self, name: String, scope: Span, from: usize, listed: bool) {
        self.declarations
            .entry(name)
            .or_default()
            .push(ScopedDeclaration {
                scope,
                from,
                listed,
            });
    }

    /// Record the declarations of statement `root`, which the procedural
    /// scope `scope` holds, if any, and of the statements in it, each in
    /// the innermost scope around it. A worklist, since bodies nest
    /// arbitrarily deep.
    fn statements(
        &mut self,
        root: native::StatementId,
        scope: Option<Span>,
        file: &File<'_>,
    ) -> Converted<()> {
        let native = file.syntax_tree.declarations();
        let mut pending = vec![(root, scope)];
        while let Some((id, scope)) = pending.pop() {
            let statement = native.statement(id);
            let span = file.span(statement.tokens)?;
            let mut scope = scope;
            match &statement.kind {
                native::StatementKind::Block { .. } | native::StatementKind::Parallel { .. } => {
                    scope = Some(span);
                }
                native::StatementKind::Loop {
                    kind: native::LoopSyntax::For(_),
                    ..
                } => {
                    // A loop's variables are its own.
                    scope = Some(span);
                    for name in statement_declarations(&statement.kind, native) {
                        self.declare(native_name(name), span, file.name_span(name).0, true);
                    }
                }
                native::StatementKind::Loop {
                    kind: native::LoopSyntax::Foreach(header),
                    ..
                } => {
                    scope = Some(span);
                    for name in header.variables.iter().flatten() {
                        self.declare(native_name(name), span, file.name_span(name).0, false);
                    }
                }
                kind => {
                    if let Some(scope) = scope {
                        // Each declarator hides from its own name on: the
                        // initializers before it do not see it.
                        for name in statement_declarations(kind, native) {
                            self.declare(native_name(name), scope, file.name_span(name).0, true);
                        }
                    }
                }
            }
            pending.extend(statement.kind.children().map(|child| (child, scope)));
        }
        Ok(())
    }

    /// How many declarations of `name` procedural scopes make, as
    /// [`declared_names`] lists them.
    fn declarations(&self, name: &str) -> usize {
        self.declarations.get(name).map_or(0, |declarations| {
            declarations
                .iter()
                .filter(|declaration| declaration.listed)
                .count()
        })
    }

    /// Whether a declaration of `name` hides the interface item at source
    /// offset `at`: inside its scope, after it.
    fn hides(&self, name: &str, at: usize) -> bool {
        self.declarations.get(name).is_some_and(|declarations| {
            declarations.iter().any(|declaration| {
                declaration.from <= at && declaration.scope.0 <= at && at < declaration.scope.1
            })
        })
    }
}

fn clone_module_name(module: &str, bindings: &[PortBinding]) -> String {
    let mut name = module.to_string();
    if bindings.iter().any(|binding| binding.modport.is_some()) {
        // Only some actuals may select a view. Include the formal too,
        // and delimit each identifier even when it contains a '$'.
        name.push_str("$%view");
        for binding in bindings {
            for component in [
                binding.formal.as_str(),
                &binding.interface,
                binding.modport.as_deref().unwrap_or_default(),
            ] {
                name.push_str(&format!("${}${component}", component.len()));
            }
        }
    } else {
        for binding in bindings {
            name.push_str(SEPARATOR);
            name.push_str(&binding.interface);
        }
    }
    name
}

/// Add to `writes` the start offsets of the actual arguments of `call`
/// that the called subroutine may write. A subroutine is found by name;
/// when its declarations disagree about an argument, the call is
/// rejected.
fn written_arguments(
    call: &native::Expr,
    local: &Scope,
    handle_interface: &dyn Fn(&str) -> Option<String>,
    file: &File<'_>,
    file_index: usize,
    subroutines: &HashMap<String, Vec<(Scope, usize, SubroutinePorts)>>,
    imports: &[(String, Option<String>)],
    writes: &mut HashSet<usize>,
) -> Result<(), AnalyzerError> {
    let native = file.syntax_tree.declarations();
    let native::ExprKind::Call {
        expression,
        arguments,
    } = &call.kind
    else {
        return Ok(());
    };
    let (callee, package, handle) = match &native.expression(*expression).kind {
        native::ExprKind::Name(name) => (native_name(name), None, None),
        native::ExprKind::Member {
            expression,
            separator,
            name,
        } => {
            if separator == "::" {
                (
                    native_name(name),
                    expression_name(*expression, native),
                    None,
                )
            } else if separator == "." {
                let mut base = *expression;
                while let native::ExprKind::Select { expression, .. } = native.expression(base).kind
                {
                    base = expression;
                }
                (native_name(name), None, expression_name(base, native))
            } else {
                return Ok(());
            }
        }
        _ => return Ok(()),
    };
    let Some(declared) = subroutines.get(&callee) else {
        return Ok(());
    };
    // The declarations the call can refer to: of the named package, of an
    // interface for a call through a handle, or of the calling module or
    // interface itself, and otherwise of the compilation unit or a package
    // that `imports` import it from.
    // Compilation-unit names and generate block spans are local to a file.
    let in_scope = |filter: &dyn Fn(&Scope) -> bool| -> Vec<&SubroutinePorts> {
        declared
            .iter()
            .filter(|(scope, index, _)| {
                (*index == file_index || !matches!(scope, Scope::Unit | Scope::Generate(_)))
                    && filter(scope)
            })
            .map(|(_, _, ports)| ports)
            .collect()
    };
    let declarations = if let Some(package) = package {
        in_scope(&|scope| match scope {
            Scope::Package(name) => *name == package,
            Scope::Unit => package == "$unit",
            _ => false,
        })
    } else if let Some(handle) = handle {
        match handle_interface(&handle) {
            Some(interface) => in_scope(&|scope| *scope == Scope::Interface(interface.clone())),
            None => in_scope(&|scope| matches!(scope, Scope::Interface(_))),
        }
    } else {
        // A simple name binds to the innermost enclosing block that
        // declares it. A sibling block's declaration is never visible.
        let call_span = file.span(call.tokens)?;
        let enclosing = declared
            .iter()
            .filter_map(|(scope, index, _)| match scope {
                Scope::Generate((start, end))
                    if *index == file_index && *start <= call_span.0 && call_span.1 <= *end =>
                {
                    Some((end - start, scope))
                }
                _ => None,
            })
            .min_by_key(|(size, _)| *size)
            .map_or(local, |(_, scope)| scope);
        let own = in_scope(&|scope| scope == enclosing);
        if own.is_empty() {
            in_scope(&|scope| match scope {
                Scope::Package(package) => imports.iter().any(|(imported, item)| {
                    imported == package && item.as_ref().is_none_or(|item| *item == callee)
                }),
                Scope::Unit => true,
                _ => false,
            })
        } else {
            own
        }
    };
    // Positional actuals by index, named ones by formal name.
    let actuals = arguments
        .iter()
        .enumerate()
        .filter_map(|(index, argument)| {
            argument.value.map(|actual| {
                (
                    argument
                        .name
                        .as_ref()
                        .map_or(Ok(index), |name| Err(native_name(name))),
                    actual,
                )
            })
        });
    for (formal, actual) in actuals {
        let mut directions = declarations.iter().filter_map(|ports| match &formal {
            Ok(index) => ports.get(*index).map(|(_, writes)| *writes),
            Err(formal) => ports
                .iter()
                .find(|(name, _)| name.as_deref() == Some(formal.as_str()))
                .map(|(_, writes)| *writes),
        });
        let Some(first) = directions.next() else {
            continue;
        };
        if directions.any(|writes| writes != first) {
            return Err(unsupported(format!(
                "call of `{callee}`, whose declarations disagree about the direction of an argument, in a module with interface ports"
            )));
        }
        if first {
            written_expression(actual, file, writes);
        }
    }
    Ok(())
}

/// The package imports under `root`, each with the scope it is visible in:
/// the innermost subroutine or block around it, or `root`.
fn scoped_imports(
    handle: ScopeHandle,
    file: &File<'_>,
) -> Result<Vec<(Span, Vec<(String, Option<String>)>)>, AnalyzerError> {
    let root_span = file.span(
        handle
            .unit(file.syntax_tree.declarations())
            .ok_or_else(|| unsupported("missing native import scope"))?
            .tokens,
    )?;
    let mut scopes = Vec::new();
    let mut imports = Vec::new();
    let scoped = file.syntax_tree.scoped(handle)?;
    for view in package_owners::scope(&scoped)? {
        if file
            .syntax_tree
            .declarations()
            .package_binding(view.id)
            .kind
            == celox_sv_syntax::PackageBindingKind::Import
        {
            imports.push((
                file.binding_span(&view)?,
                imported_items(view.id, &file.syntax_tree)?,
            ));
        }
    }
    let native = file.syntax_tree.declarations();
    let unit = scoped.root_unit()?;
    for id in body_items(unit, native)? {
        if matches!(
            native.body_item(id).kind,
            native::BodyItemKind::Block { .. }
                | native::BodyItemKind::Loop { .. }
                | native::BodyItemKind::Subroutine(_)
        ) {
            scopes.extend(file.range_span(native.body_item(id).tokens));
        }
    }
    for statement in &native.statements {
        if unit.tokens.start <= statement.tokens.start
            && statement.tokens.end <= unit.tokens.end
            && matches!(
                statement.kind,
                native::StatementKind::Block { .. } | native::StatementKind::Parallel { .. }
            )
        {
            scopes.extend(file.range_span(statement.tokens));
        }
    }
    Ok(imports
        .into_iter()
        .map(|(span, imported)| {
            let scope = scopes
                .iter()
                .filter(|scope| scope.0 <= span.0 && span.1 <= scope.1)
                .min_by_key(|scope| scope.1 - scope.0)
                .copied()
                .unwrap_or(root_span);
            (scope, imported)
        })
        .collect())
}

/// The imports visible at `span`: `outer` ones and the `scoped` ones whose
/// scope contains it.
fn visible_imports(
    outer: &[(String, Option<String>)],
    scoped: &[(Span, Vec<(String, Option<String>)>)],
    span: Span,
) -> Vec<(String, Option<String>)> {
    let mut imports = outer.to_vec();
    for (scope, imported) in scoped {
        if scope.0 <= span.0 && span.1 <= scope.1 {
            imports.extend(imported.iter().cloned());
        }
    }
    imports
}

/// Record the start of `expression`, and of each name in it outside a
/// select, as an assignment target, for a concatenation of members.
fn written_expression(expression: ExprId, file: &File<'_>, writes: &mut HashSet<usize>) {
    let native = file.syntax_tree.declarations();
    let mut pending = vec![expression];
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let expression = native.expression(id);
        writes.extend(file.local_start(expression.tokens));
        match &expression.kind {
            native::ExprKind::Select { expression, .. }
            | native::ExprKind::Member { expression, .. }
            | native::ExprKind::Group(expression) => pending.push(*expression),
            native::ExprKind::Concatenation(items) => pending.extend(items),
            _ => {}
        }
    }
}
fn readmem_destination(call: &native::Expr, file: &File<'_>) -> Converted<Option<ExprId>> {
    let native::ExprKind::Call {
        expression,
        arguments,
    } = &call.kind
    else {
        return Ok(None);
    };
    let Some(name) = expression_name(*expression, file.syntax_tree.declarations()) else {
        return Ok(None);
    };
    let Some(position) = SystemTask::from_name(&name).and_then(SystemTask::memory_destination)
    else {
        return Ok(None);
    };
    Ok(arguments.get(position).and_then(|argument| argument.value))
}

/// Whether `code` has a backtick outside comments and string literals, for
/// a macro or compiler directive.
fn has_directive(code: &str) -> bool {
    let mut chars = code.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '`' => return true,
            '"' => {
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => {
                            chars.next();
                        }
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut previous = ' ';
                for c in chars.by_ref() {
                    if previous == '*' && c == '/' {
                        break;
                    }
                    previous = c;
                }
            }
            _ => {}
        }
    }
    false
}

/// The compilation-unit package imports of `file` and what they import.
fn unit_imports(
    file: &File<'_>,
) -> Result<Vec<(Span, Vec<(String, Option<String>)>)>, AnalyzerError> {
    let mut imports = Vec::new();
    for view in package_owners::compilation(&file.syntax_tree)? {
        if file
            .syntax_tree
            .declarations()
            .package_binding(view.id)
            .kind
            == celox_sv_syntax::PackageBindingKind::Import
        {
            imports.push((
                file.binding_span(&view)?,
                imported_items(view.id, &file.syntax_tree)?,
            ));
        }
    }
    Ok(imports)
}

/// What the package imports under `root` import: `(package, item)`, with
/// no item for a wildcard import.
fn imported_items(
    id: celox_sv_syntax::PackageBindingId,
    syntax_tree: &SyntaxTree,
) -> Result<Vec<(String, Option<String>)>, AnalyzerError> {
    use celox_sv_syntax::{PackageBindingItemKind, PackageBindingKind};
    let binding = syntax_tree.declarations().package_binding(id);
    if binding.kind != PackageBindingKind::Import {
        return Err(AnalyzerError::Parse(
            "native dependency import has a different declaration kind".into(),
        ));
    }
    Ok(binding
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            PackageBindingItemKind::Named { package, name } => Some((
                normalize_identifier(&package.spelling),
                Some(normalize_identifier(&name.spelling)),
            )),
            PackageBindingItemKind::Wildcard(package) => {
                Some((normalize_identifier(&package.spelling), None))
            }
            PackageBindingItemKind::All => None,
        })
        .collect())
}

/// The scope that declares a subroutine.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Scope {
    Module(String),
    Interface(String),
    Package(String),
    /// A generate block is a scope, including an unnamed or implicit
    /// block of a conditional generate construct (23.9, 27.5).
    Generate(Span),
    /// A class or program, whose subroutines a module cannot call by a
    /// plain name.
    Other,
    /// The compilation unit.
    Unit,
}

impl Scope {
    /// The design elements, generate blocks and classes with their spans.
    fn collect(file: &File<'_>) -> Converted<Vec<(Span, Self)>> {
        let mut scopes = Vec::new();
        let native = file.syntax_tree.declarations();
        for (_, unit) in roots(&file.syntax_tree)? {
            let name = file.syntax_tree.module_key(unit).to_owned();
            let scope = match unit.kind {
                native::UnitKind::Module => Self::Module(name),
                native::UnitKind::Interface => Self::Interface(name),
                native::UnitKind::Package => Self::Package(name),
                _ => Self::Other,
            };
            if matches!(scope, Self::Module(_) | Self::Interface(_)) {
                for span in block_spans(unit, file)? {
                    scopes.push((span, Self::Generate(span)));
                }
            }
            scopes.push((file.unit_span(unit)?, scope));
        }
        for item in &native.body_items {
            if let native::BodyItemKind::Unconverted { category, .. } = &item.kind
                && category == "class"
            {
                scopes.push((file.span(item.tokens)?, Self::Other));
            }
        }
        Ok(scopes)
    }

    /// The innermost of `scopes` containing `span`.
    fn of(span: Span, scopes: &[(Span, Self)]) -> Self {
        scopes
            .iter()
            .filter(|(outer, _)| outer.0 <= span.0 && span.1 <= outer.1)
            .min_by_key(|(outer, _)| outer.1 - outer.0)
            .map_or(Self::Unit, |(_, scope)| scope.clone())
    }
}

/// Where an access in a module body is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Context {
    Module,
    /// Inside a generate construct, whose conditions and loop bounds are
    /// not evaluated here.
    Generate,
    /// Inside a function or task, which may never be called.
    Subroutine,
    /// Connected to a port of a module whose port directions are not known
    /// here.
    UnknownPort,
}

impl Context {
    fn of(span: Span, generates: &[Span], subroutines: &[Span]) -> Self {
        let inside = |spans: &[Span]| {
            spans
                .iter()
                .any(|outer| outer.0 <= span.0 && span.1 <= outer.1)
        };
        if inside(subroutines) {
            Self::Subroutine
        } else if inside(generates) {
            Self::Generate
        } else {
            Self::Module
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Module => "in the body",
            Self::Generate => "inside a generate construct",
            Self::Subroutine => "inside a function or task",
            Self::UnknownPort => "through a port of a module that is not analyzed here",
        }
    }
}

/// The ports of a subroutine in order: the name, unless omitted, and whether
/// the subroutine may write the actual argument (`output`, `inout`, `ref`).
type SubroutinePorts = Vec<(Option<String>, bool)>;

fn subroutine_ports(subroutine: &native::Subroutine) -> SubroutinePorts {
    let mut inherited = false;
    subroutine
        .ports
        .iter()
        .flatten()
        .chain(
            subroutine
                .port_declarations
                .iter()
                .flat_map(|group| &group.ports),
        )
        .map(|port| {
            if let Some(direction) = port.direction {
                inherited = direction != native::Direction::Input
                    && !(direction == native::Direction::Ref && port.constant);
            }
            (port.name.as_ref().map(native_name), inherited)
        })
        .collect()
}

#[derive(Default)]
struct ModuleUses {
    /// `(handle, member, context)` assignment targets, including actual
    /// arguments of subroutine ports that write them.
    writes: Vec<(String, String, Context)>,
    /// Synchronous drives target a signal without writing it directly.
    clocking_drives: Vec<(String, String, Context)>,
    /// `(handle, item, context)` references, including function calls.
    references: Vec<(String, String, Context)>,
    children: Vec<ChildBinding>,
}

/// A reference to an interface handle found in the tokens.
struct TokenReference {
    handle: String,
    /// The span of the element selects between the handle and the item.
    selects: Option<Span>,
    /// The item after the handle and its selects, with its span.
    item: Option<(String, Span)>,
    /// The span of the handle name.
    span: Span,
}

/// Whether a primary has a class qualifier or package scope. The parser
/// gives a plain name an empty class qualifier.
/// The interface handle an actual names, optionally selected and qualified by a modport.
fn actual_handle(expression: ExprId, file: &File<'_>) -> Converted<Option<Actual>> {
    let native = file.syntax_tree.declarations();
    let mut base = expression_binding::ungroup(expression, native);
    let mut modport = None;
    if let native::ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(base).kind
    {
        if separator != "." {
            return Ok(None);
        }
        modport = Some(native_name(name));
        base = expression_binding::ungroup(*expression, native);
    }
    let end = native.expression(base).tokens.end;
    let mut selected = false;
    while let native::ExprKind::Select { expression, .. } = &native.expression(base).kind {
        selected = true;
        base = expression_binding::ungroup(*expression, native);
    }
    let native::ExprKind::Name(name) = &native.expression(base).kind else {
        return Ok(None);
    };
    let start = native.expression(base).tokens.end;
    let selects = if selected {
        file.range_span(native::TokenRange { start, end })
    } else {
        None
    };
    Ok(Some(Actual {
        handle: native_name(name),
        selects,
        modport,
    }))
}
#[derive(Clone, Copy)]
enum Connection {
    Explicit(Option<ExprId>),
    Implicit(Span),
}
impl Connection {
    /// Resolve `.p` and `.p(p)` through the same lexical handle lookup.
    fn interface_actual(self, formal: &str, file: &File<'_>) -> Converted<Option<(Actual, Span)>> {
        match self {
            Self::Implicit(span) => Ok(Some((
                Actual {
                    handle: formal.to_string(),
                    selects: None,
                    modport: None,
                },
                span,
            ))),
            Self::Explicit(Some(expression)) => actual_handle(expression, file)?
                .map(|actual| file.expression_span(expression).map(|span| (actual, span)))
                .transpose(),
            Self::Explicit(None) => Ok(None),
        }
    }
}
fn connections(
    instance: &native::InstanceDeclarator,
    module: &ModuleDecl,
    file: &File<'_>,
    strict: bool,
) -> Converted<Vec<(String, Connection)>> {
    use native::{ConnectionValue, InstanceConnectionKind};
    if instance.connections.is_empty() {
        return Ok(Vec::new());
    }
    if instance
        .connections
        .iter()
        .all(|connection| matches!(connection.kind, InstanceConnectionKind::Ordered(_)))
    {
        if instance.connections.len() == 1
            && matches!(
                instance.connections[0].kind,
                InstanceConnectionKind::Ordered(None)
            )
            && module.ports.is_empty()
        {
            return Ok(Vec::new());
        }
        if instance.connections.len() > module.ports.len() {
            return Err(unsupported(format!(
                "more port connections than ports of `{}`",
                module.name
            )));
        }
        return Ok(module
            .ports
            .iter()
            .enumerate()
            .map(|(index, port)| {
                let actual =
                    instance
                        .connections
                        .get(index)
                        .and_then(|connection| match connection.kind {
                            InstanceConnectionKind::Ordered(value) => value,
                            _ => None,
                        });
                (port.name.clone(), Connection::Explicit(actual))
            })
            .collect());
    }
    let mut connections = Vec::new();
    let mut wildcard = None;
    for connection in &instance.connections {
        match &connection.kind {
            InstanceConnectionKind::Named { name, value } => {
                let formal = native_name(name);
                let actual = match value {
                    ConnectionValue::Expression(id) => Connection::Explicit(Some(*id)),
                    ConnectionValue::Empty => Connection::Explicit(None),
                    ConnectionValue::Implicit if !strict => continue,
                    ConnectionValue::Implicit => Connection::Implicit(file.name_span(name)),
                };
                connections.push((formal, actual));
            }
            InstanceConnectionKind::Wildcard if !strict => {}
            InstanceConnectionKind::Wildcard => wildcard = Some(file.span(connection.tokens)?),
            _ => return Err(unsupported("mixed named and positional port connections")),
        }
    }
    if strict {
        for port in &module.ports {
            let Some(interface) = &port.interface else {
                continue;
            };
            if connections.iter().any(|(formal, _)| formal == &port.name) {
                continue;
            }
            // `.*` connects each port left unnamed as `.name` does
            // (IEEE 1800-2023 23.3.2.4); an implicit connection cannot bind
            // a generic interface port (25.3.3).
            let actual = match wildcard {
                Some(_) if interface.interface.is_none() => {
                    return Err(unsupported(format!(
                        "wildcard connection of generic interface port `{}`",
                        port.name
                    )));
                }
                Some(span) => Connection::Implicit(span),
                None => Connection::Explicit(None),
            };
            connections.push((port.name.clone(), actual));
        }
    }
    Ok(connections)
}
fn parameter_overrides(
    arguments: Option<&[native::Argument]>,
    parameters: &[String],
    file: &File<'_>,
) -> Converted<Vec<(String, Span)>> {
    let Some(arguments) = arguments else {
        return Ok(Vec::new());
    };
    if arguments.iter().all(|argument| argument.name.is_none())
        && arguments.len() > parameters.len()
    {
        return Err(unsupported("more parameter values than parameters"));
    }
    arguments
        .iter()
        .enumerate()
        .filter_map(|(index, argument)| {
            let expression = argument.value?;
            let parameter = argument
                .name
                .as_ref()
                .map(native_name)
                .or_else(|| parameters.get(index).cloned())?;
            Some(
                file.expression_span(expression)
                    .map(|span| (parameter, span)),
            )
        })
        .collect()
}
fn check_no_connections(instance: &native::InstanceDeclarator, interface: &str) -> Converted<()> {
    if instance.connections.is_empty()
        || matches!(
            instance.connections.as_slice(),
            [native::InstanceConnection {
                kind: native::InstanceConnectionKind::Ordered(None),
                ..
            }]
        )
    {
        Ok(())
    } else {
        Err(unsupported(format!("ports of interface `{interface}`")))
    }
}

impl InterfaceDecl {
    fn collect(
        handle: ScopeHandle,
        file_index: usize,
        file: &File<'_>,
        interfaces: &HashSet<String>,
        programs: &HashSet<String>,
    ) -> Converted<Self> {
        let tree = file.syntax_tree.scoped(handle)?;
        let unit = tree.root_unit()?;
        let native = tree.declarations();
        let interface_name = native_name(&unit.name);
        let span = file.unit_span(unit)?;
        let mut interface = Self {
            scope: handle,
            name: interface_name.clone(),
            file: file_index,
            start: span.0,
            has_parameter_port_list: unit.parameters.is_some(),
            uses_macros: {
                let first = native
                    .sources
                    .invocation(native.token_slice().at(unit.tokens.start).origin);
                let last = native
                    .sources
                    .invocation(native.token_slice().at(unit.tokens.end - 1).origin);
                first.file == last.file
                    && native
                        .sources
                        .file(first.file)
                        .text
                        .get(first.start..last.end)
                        .is_some_and(has_directive)
            },
            parameters: Vec::new(),
            reflected_parameters: Vec::new(),
            type_parameters: Vec::new(),
            parameter_order: Vec::new(),
            items: Vec::new(),
            members: Vec::new(),
            has_ports: !unit.ports.is_empty(),
            functions: Vec::new(),
            modports: HashMap::default(),
            names: HashSet::default(),
            covergroups: HashMap::default(),
            types: HashMap::default(),
            references: Vec::new(),
            lvalues: HashSet::default(),
            clockings: HashMap::default(),
            clocking_members: Vec::new(),
            clocking_outputs: Vec::new(),
        };
        let mut direction = PortDirection::Unspecified;
        let mut variable = false;
        for port in &unit.ports {
            let native::PortKind::Named(name) = &port.kind else {
                return Err(unsupported(format!(
                    "non-ANSI ports of interface `{interface_name}`"
                )));
            };
            if interface_port_type(port, native, &|name| interfaces.contains(name)).is_some() {
                continue;
            }
            direction = port
                .direction
                .map(type_binding::port_direction)
                .unwrap_or(direction);
            variable = declarations::port_variable(native, port, direction, variable);
            interface.add_member(Member {
                name: native_name(name),
                variable,
                data_type: port
                    .data_type
                    .and_then(|id| file.range_span(native.data_type(id).tokens)),
                dimensions: port
                    .dimensions
                    .iter()
                    .map(|dimension| file.span(dimension.tokens))
                    .collect::<Converted<_>>()?,
                // A port default is not a variable initializer.
                initializer: None,
            })?;
        }
        for id in &unit.package_bindings {
            let binding = native.package_binding(*id);
            if unit.header.start <= binding.tokens.start && binding.tokens.end <= unit.header.end {
                interface.items.push(Item::Constant {
                    span: file.span(binding.tokens)?,
                    header: HeaderForm::Import {
                        imports: imported_items(*id, &tree)?,
                    },
                });
            }
        }
        for parameter in unit.parameters.iter().flatten() {
            interface.collect_parameter(parameter, true, file)?;
        }
        for id in crate::source_tree::unit_items(unit, native) {
            // A clocking block may be a generate item. A modport
            // declaration must be directly in the interface (A.1.6).
            if matches!(native.body_item(id).kind, native::BodyItemKind::Modport(_))
                && !unit.items.contains(&id)
            {
                return Err(AnalyzerError::Parse(
                    "modport declaration in a generate region (IEEE 1800-2023 A.1.6)".into(),
                ));
            }
            interface.collect_item(id, file, interfaces, programs)?;
        }
        for (modport, items) in &interface.modports {
            for item in items {
                let (name, expected) = match item {
                    ModportItem::Member(_, member) if interface.member(member).is_none() => {
                        (member, "a member")
                    }
                    ModportItem::Ref(member)
                        if !interface.member(member).is_some_and(|m| m.variable) =>
                    {
                        (member, "a variable")
                    }
                    ModportItem::Clocking(block) if !interface.clockings.contains_key(block) => {
                        (block, "a clocking block")
                    }
                    ModportItem::Import(function) if interface.function(function).is_none() => {
                        (function, "a function")
                    }
                    _ => continue,
                };
                return Err(AnalyzerError::UnknownModportItem {
                    interface: interface_name,
                    modport: modport.clone(),
                    name: name.clone(),
                    expected,
                });
            }
        }
        let mut declared: HashMap<String, usize> = HashMap::default();
        for name in declared_names(unit, file)? {
            *declared.entry(name).or_default() += 1;
        }
        // A formal or a declaration in a subroutine, block or loop shadows an
        // interface item there (IEEE 1800-2023 23.9); a name it hides is
        // not a reference to the item.
        let procedural = ProceduralScopes::collect(unit, file)?;
        for (name, count) in &declared {
            if *count > 1
                && interface.names.contains(name)
                && count.saturating_sub(procedural.declarations(name)) > 1
            {
                return Err(unsupported(format!(
                    "declaration of `{name}` in a nested scope of interface `{interface_name}`, which shadows an interface item"
                )));
            }
        }
        for id in body_items(unit, native)? {
            if let native::BodyItemKind::Block {
                leading_label,
                label,
                ..
            } = &native.body_item(id).kind
            {
                if let Some(name) = label.as_ref().or(leading_label.as_ref()) {
                    interface.names.insert(native_name(name));
                }
            }
        }
        let qualified: HashSet<_> = native
            .expressions
            .iter()
            .filter_map(|expression| match &expression.kind {
                native::ExprKind::Member {
                    expression,
                    separator,
                    ..
                } if separator == "::" => Some(native.expression(*expression).tokens.start),
                _ => None,
            })
            .collect();
        for expression in &native.expressions {
            if expression.tokens.start < unit.tokens.start
                || expression.tokens.end > unit.tokens.end
            {
                continue;
            }
            if let native::ExprKind::Name(name) = &expression.kind {
                let name_text = native_name(name);
                if name_text.strip_prefix("genblk").is_some_and(|suffix| {
                    !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
                }) && !declared.contains_key(&name_text)
                {
                    return Err(unsupported(format!(
                        "reference to the implicit generate block name `{name_text}` in interface `{interface_name}`"
                    )));
                }
                if interface.names.contains(&name_text)
                    && !qualified.contains(&expression.tokens.start)
                    && !procedural.hides(&name_text, file.name_span(name).0)
                {
                    interface.references.push((file.name_span(name), name_text));
                }
            }
            if let native::ExprKind::Unary {
                operator,
                expression,
                ..
            } = &expression.kind
                && matches!(operator.as_str(), "++" | "--")
            {
                written_expression(*expression, file, &mut interface.lvalues);
            }
            if let Some(destination) = readmem_destination(expression, file)? {
                written_expression(destination, file, &mut interface.lvalues);
            }
        }
        for ty in &native.types {
            if unit.tokens.start <= ty.tokens.start
                && ty.tokens.end <= unit.tokens.end
                && let native::DataTypeKind::Named(path) = &ty.kind
                && let [segment] = path.as_slice()
            {
                let name = native_name(&segment.name);
                if interface.names.contains(&name)
                    && !procedural.hides(&name, file.name_span(&segment.name).0)
                {
                    interface
                        .references
                        .push((file.name_span(&segment.name), name));
                }
            }
        }
        for statement in &native.statements {
            if unit.tokens.start <= statement.tokens.start
                && statement.tokens.end <= unit.tokens.end
                && let native::StatementKind::Assignment { left, .. } = statement.kind
            {
                written_expression(left, file, &mut interface.lvalues);
            }
        }
        for assignment in &native.assign_statements {
            if unit.tokens.start <= assignment.tokens.start
                && assignment.tokens.end <= unit.tokens.end
            {
                for assignment in &assignment.assignments {
                    written_expression(assignment.left, file, &mut interface.lvalues);
                    let mut base = assignment.left;
                    while let native::ExprKind::Select { expression, .. } =
                        native.expression(base).kind
                    {
                        base = expression;
                    }
                    if !interface.uses_macros
                        && let native::ExprKind::Name(name) = &native.expression(base).kind
                    {
                        let name = native_name(name);
                        if !interface.names.contains(&name) && !declared.contains_key(&name) {
                            return Err(unsupported(format!(
                                "implicit net `{name}` in interface `{interface_name}`"
                            )));
                        }
                    }
                }
            }
        }
        Ok(interface)
    }
    fn collect_parameter(
        &mut self,
        parameter: &native::Parameter,
        header: bool,
        file: &File<'_>,
    ) -> Converted<()> {
        let local = parameter.local || (!header && self.has_parameter_port_list);
        let native::ParameterKind::Value {
            data_type,
            dimensions,
            default,
        } = &parameter.kind
        else {
            let name = native_name(&parameter.name);
            self.declare(name.clone())?;
            if !local {
                self.parameter_order.push(name.clone());
                self.type_parameters.push(name);
                return Ok(());
            }
            self.items.push(Item::Constant {
                span: file.span(parameter.tokens)?,
                header: HeaderForm::Constant,
            });
            return Ok(());
        };
        self.reflected_parameters.push(native_name(&parameter.name));
        if local {
            self.declare(native_name(&parameter.name))?;
            self.items.push(Item::Constant {
                span: file.span(parameter.tokens)?,
                header: HeaderForm::Constant,
            });
            return Ok(());
        }
        if !dimensions.is_empty() {
            return Err(unsupported(format!(
                "unpacked array parameter of interface `{}`",
                self.name
            )));
        }
        let name = native_name(&parameter.name);
        self.declare(name.clone())?;
        self.parameter_order.push(name.clone());
        self.items.push(Item::Parameter(self.parameters.len()));
        self.parameters.push(InterfaceParameter {
            name,
            data_type: file
                .range_span(file.syntax_tree.declarations().data_type(*data_type).tokens),
            default: default.map(|id| file.expression_span(id)).transpose()?,
        });
        Ok(())
    }
    fn collect_item(
        &mut self,
        id: BodyId,
        file: &File<'_>,
        interfaces: &HashSet<String>,
        programs: &HashSet<String>,
    ) -> Converted<()> {
        let native = file.syntax_tree.declarations();
        let item = native.body_item(id);
        let span = file.span(item.tokens)?;
        match &item.kind {
            native::BodyItemKind::Modport(id) => {
                self.collect_modports(native.modport_declaration(*id))?
            }
            native::BodyItemKind::Time(_) => {}
            native::BodyItemKind::Parameter(id) => {
                for parameter in &native.parameter_declaration(*id).parameters {
                    self.collect_parameter(parameter, false, file)?;
                }
            }
            native::BodyItemKind::TypeAlias(id) => {
                let alias = native.type_alias(*id);
                if matches!(alias.target, native::TypeAliasTarget::Forward(_)) {
                    return Err(unsupported(format!(
                        "forward type declaration in interface `{}`",
                        self.name
                    )));
                }
                // The alias and its unpacked dimensions are elaborated
                // in the scope of each instance, just like a packed type.
                self.declare(native_name(&alias.name))?;
                self.types.insert(native_name(&alias.name), span);
                self.items.push(Item::Constant {
                    span,
                    header: HeaderForm::Constant,
                });
            }
            native::BodyItemKind::PackageBinding(id) => {
                self.items.push(Item::Constant {
                    span,
                    header: HeaderForm::Import {
                        imports: imported_items(*id, &file.syntax_tree)?,
                    },
                });
            }
            native::BodyItemKind::Dpi(id) => {
                let decl = native.dpi_declaration(*id);
                if decl.import {
                    let name = native_name(&decl.name);
                    self.declare(name.clone())?;
                    self.functions.push(Function { name, span });
                    self.items.push(Item::Function);
                }
            }
            native::BodyItemKind::Subroutine(id) => {
                let subroutine = native.subroutine(*id);
                if subroutine.prototype {
                    return Err(unsupported(format!(
                        "extern subroutine in interface `{}`",
                        self.name
                    )));
                }
                // A constructor belongs to a class (IEEE 1800-2023 8.7).
                if subroutine.kind == native::SubroutineKind::Constructor {
                    return Err(unsupported(format!(
                        "constructor in interface `{}`",
                        self.name
                    )));
                }
                let name = native_name(&subroutine.name);
                self.declare(name.clone())?;
                self.functions.push(Function { name, span });
                self.items.push(Item::Function);
            }
            native::BodyItemKind::Data(id) => {
                let declaration = match native.data_declaration(*id) {
                    // A static interface variable may allocate its value at
                    // declaration time (6.8). The interface body binds the
                    // initializer in each instance, including covergroups.
                    native::DataDeclaration::Variables(declaration)
                    | native::DataDeclaration::Constructed(declaration) => declaration,
                    native::DataDeclaration::Unconverted(_) => {
                        return Err(unsupported(format!(
                            "dynamic array or class variable in interface `{}`",
                            self.name
                        )));
                    }
                };
                if declaration.constant {
                    return Err(unsupported(format!(
                        "const variable in interface `{}`",
                        self.name
                    )));
                }
                let data_type = file.range_span(native.data_type(declaration.data_type).tokens);
                for variable in &declaration.variables {
                    self.add_member(Member {
                        variable: true,
                        name: native_name(&variable.name),
                        data_type,
                        dimensions: variable
                            .dimensions
                            .iter()
                            .map(|dimension| file.span(dimension.tokens))
                            .collect::<Converted<_>>()?,
                        initializer: variable
                            .value
                            .map(|id| file.expression_span(id))
                            .transpose()?,
                    })?;
                }
            }
            native::BodyItemKind::Net(id) => {
                let declaration = native.net_declaration(*id);
                if declaration.net_type == "interconnect" {
                    return Err(unsupported(format!(
                        "interconnect in interface `{}`",
                        self.name
                    )));
                }
                if declaration.strength.is_some()
                    || declaration.vector.is_some()
                    || declaration.delay.is_some()
                {
                    return Err(unsupported(format!(
                        "net strength, vectored, or delay in interface `{}`",
                        self.name
                    )));
                }
                let data_type = file.range_span(native.data_type(declaration.data_type).tokens);
                for variable in &declaration.variables {
                    self.add_member(Member {
                        variable: false,
                        name: native_name(&variable.name),
                        data_type,
                        dimensions: variable
                            .dimensions
                            .iter()
                            .map(|dimension| file.span(dimension.tokens))
                            .collect::<Converted<_>>()?,
                        initializer: variable
                            .value
                            .map(|id| file.expression_span(id))
                            .transpose()?,
                    })?;
                }
            }
            native::BodyItemKind::Unit(id)
                if native.unit(*id).kind == native::UnitKind::Program =>
            {
                self.items.push(Item::Process(span));
            }
            native::BodyItemKind::Instance(id) => {
                let declaration = native.instantiation(*id);
                let target = file.syntax_tree.instantiated_key(declaration);
                if interfaces.contains(target) || programs.contains(target) {
                    for instance in &declaration.instances {
                        self.declare(native_name(&instance.name))?;
                    }
                    self.items.push(Item::Process(span));
                    return Ok(());
                }
                if declaration.parameters.is_some()
                    || declaration
                        .instances
                        .iter()
                        .any(|instance| !instance.connections.is_empty())
                {
                    return Err(unsupported(format!(
                        "instantiation, assertion, or alias in interface `{}`",
                        self.name
                    )));
                }
                let data_type = Some(file.name_span(&declaration.name));
                for variable in &declaration.instances {
                    self.add_member(Member {
                        variable: true,
                        name: native_name(&variable.name),
                        data_type,
                        dimensions: variable
                            .dimensions
                            .iter()
                            .map(|dimension| file.span(dimension.tokens))
                            .collect::<Converted<_>>()?,
                        initializer: None,
                    })?;
                }
            }
            native::BodyItemKind::Assign(_)
            | native::BodyItemKind::Procedure(_)
            | native::BodyItemKind::Region(_)
            | native::BodyItemKind::Block { .. }
            | native::BodyItemKind::Conditional { .. }
            | native::BodyItemKind::Case { .. }
            | native::BodyItemKind::Loop { .. }
            | native::BodyItemKind::Assertion(_) => self.items.push(Item::Process(span)),
            native::BodyItemKind::Unconverted { category, .. } => match category.as_str() {
                ";" => {}
                "genvar" => {
                    for token in native.token_slice().range(item.tokens.range()) {
                        if token.text != "genvar"
                            && let Some(name) = token.identifier()
                        {
                            self.names.insert(normalize_identifier(name));
                        }
                    }
                    self.items.push(Item::Process(span));
                }
                "$fatal" | "$error" | "$warning" | "$info" => self.items.push(Item::Process(span)),
                "interconnect" => {
                    return Err(unsupported(format!(
                        "interconnect in interface `{}`",
                        self.name
                    )));
                }
                "nettype" => {
                    return Err(unsupported(format!(
                        "nettype declaration in interface `{}`",
                        self.name
                    )));
                }
                "clocking" | "default" => {
                    return Err(unsupported(format!(
                        "clocking or default disable declaration in interface `{}`",
                        self.name
                    )));
                }
                // Property templates with arguments retain their token
                // range. The parser expands each use in the assertion.
                "property" | "assert" | "assume" | "cover" => self.items.push(Item::Process(span)),
                "bind" | "alias" | "restrict" => {
                    return Err(unsupported(format!(
                        "instantiation, assertion, or alias in interface `{}`",
                        self.name
                    )));
                }
                // A class of the interface with an embedded covergroup is
                // rejected as the covergroup, as it is where the interface
                // is not planned (see `covergroups::model::build`).
                "class"
                    if native.covergroups.iter().any(|covergroup| {
                        item.tokens.start <= covergroup.tokens.start
                            && covergroup.tokens.end <= item.tokens.end
                    }) =>
                {
                    return Err(unsupported(
                        "covergroup embedded in a class declared in an interface (IEEE 1800-2023 19.4, 25.3)",
                    ));
                }
                _ => {
                    return Err(unsupported(format!(
                        "task, class, or verification declaration in interface `{}`",
                        self.name
                    )));
                }
            },
            // A covergroup declares a type of the interface (IEEE 1800-2023
            // 19.3), no member: its instances are the handle variables the
            // interface declares with it, whose `new` and methods its own
            // body binds (see `covergroups::Covergroup::interface`).
            native::BodyItemKind::Covergroup(id) => {
                let name = normalize_identifier(&native.covergroup(*id).name.spelling);
                self.declare(name.clone())?;
                self.covergroups.insert(name, span);
            }
            // A clocking block declares its name; its process and its
            // variables are those of the interface body (see `clocking`).
            // Its variables are members of each instance, which calls
            // through virtual interfaces reach (25.9).
            native::BodyItemKind::Clocking(id) => {
                let Some(block) = clocking::block(native, *id)? else {
                    return Ok(());
                };
                let variables = clocking::variables(&block);
                for name in &variables {
                    self.clocking_members.push(name.clone());
                    self.add_member(Member {
                        variable: false,
                        name: name.clone(),
                        data_type: None,
                        dimensions: Vec::new(),
                        initializer: None,
                    })?;
                }
                for var in block.vars.iter().filter(|var| var.output.is_some()) {
                    for member in var.output_members() {
                        self.clocking_outputs
                            .push((block.name.clone(), var.name.clone(), member));
                    }
                }
                self.clockings.insert(block.name, variables);
                self.items.push(Item::Process(span));
            }
            _ => {
                return Err(unsupported(format!(
                    "nested declaration in interface `{}`",
                    self.name
                )));
            }
        }
        Ok(())
    }

    fn add_member(&mut self, member: Member) -> Result<(), AnalyzerError> {
        self.declare(member.name.clone())?;
        self.members.push(member);
        self.items.push(Item::Member(self.members.len() - 1));
        Ok(())
    }

    /// Declare `name` in the interface scope.
    fn declare(&mut self, name: String) -> Result<(), AnalyzerError> {
        if !self.names.insert(name.clone()) {
            return Err(AnalyzerError::DuplicateInterfaceItem {
                interface: self.name.clone(),
                name,
            });
        }
        Ok(())
    }

    fn collect_modports(&mut self, declaration: &native::ModportDeclaration) -> Converted<()> {
        for modport in &declaration.modports {
            let modport_name = native_name(&modport.name);
            let mut items = Vec::new();
            for group in &modport.ports {
                match group {
                    native::ModportPorts::Members { direction, ports } => {
                        for port in ports {
                            let native::ModportMember::Named(name) = port else {
                                return Err(unsupported(format!(
                                    "modport expression in interface `{}`",
                                    self.name
                                )));
                            };
                            let name = native_name(name);
                            items.push(match direction {
                                native::Direction::Input => {
                                    ModportItem::Member(Direction::Input, name)
                                }
                                native::Direction::Output => {
                                    ModportItem::Member(Direction::Output, name)
                                }
                                native::Direction::Ref => ModportItem::Ref(name),
                                native::Direction::Inout => {
                                    return Err(unsupported(format!(
                                        "inout modport port in interface `{}`",
                                        self.name
                                    )));
                                }
                            });
                        }
                    }
                    native::ModportPorts::Subroutines { export, ports } => {
                        if *export {
                            return Err(unsupported(format!(
                                "modport export in interface `{}`",
                                self.name
                            )));
                        }
                        for port in ports {
                            let native::ModportSubroutine::Named(name) = port else {
                                return Err(unsupported(format!(
                                    "modport import with a prototype in interface `{}`",
                                    self.name
                                )));
                            };
                            items.push(ModportItem::Import(native_name(name)));
                        }
                    }
                    native::ModportPorts::Clocking(name) => {
                        items.push(ModportItem::Clocking(native_name(name)));
                    }
                }
            }
            let mut listed = HashSet::default();
            for item in &items {
                let (ModportItem::Member(_, name)
                | ModportItem::Ref(name)
                | ModportItem::Clocking(name)
                | ModportItem::Import(name)) = item;
                if !listed.insert(name) {
                    return Err(AnalyzerError::DuplicateModportItem {
                        interface: self.name.clone(),
                        modport: modport_name,
                        name: name.clone(),
                    });
                }
            }
            if self.modports.insert(modport_name.clone(), items).is_some() {
                return Err(AnalyzerError::DuplicateModport {
                    interface: self.name.clone(),
                    name: modport_name,
                });
            }
        }
        Ok(())
    }
}

pub(crate) fn interface_port_type(
    port: &native::Port,
    native: &native::Declarations,
    is_interface: &dyn Fn(&str) -> bool,
) -> Option<(Option<String>, Option<String>)> {
    if matches!(port.kind, native::PortKind::Explicit { .. })
        || port.direction.is_some()
        || port.net_type.is_some()
        || port.variable
    {
        None
    } else {
        port.data_type
            .and_then(|id| match &native.data_type(id).kind {
                native::DataTypeKind::Interface { name, modport } => Some((
                    name.as_ref().map(native_name),
                    modport.as_ref().map(native_name),
                )),
                native::DataTypeKind::Named(path)
                    if path.len() == 1 && is_interface(&native_name(&path[0].name)) =>
                {
                    Some((Some(native_name(&path[0].name)), None))
                }
                _ => None,
            })
    }
}

impl ModuleDecl {
    fn collect(
        handle: ScopeHandle,
        file_index: usize,
        file: &File<'_>,
        is_interface: &dyn Fn(&str) -> bool,
    ) -> Converted<Self> {
        let tree = file.syntax_tree.scoped(handle)?;
        let unit = tree.root_unit()?;
        let native = tree.declarations();
        let mut ports = Vec::new();
        let mut writes = true;
        for port in &unit.ports {
            if let Some(direction) = port.direction {
                writes = direction != native::Direction::Input;
            }
            let name = match &port.kind {
                native::PortKind::Named(name) | native::PortKind::Explicit { name, .. } => {
                    native_name(name)
                }
                _ => return Err(unsupported("non-ANSI module port")),
            };
            let interface = interface_port_type(port, native, is_interface);
            let interface = interface
                .map(|(interface, modport)| -> Converted<InterfacePort> {
                    if port.default.is_some() {
                        return Err(unsupported("default value of an interface port"));
                    }
                    Ok(InterfacePort {
                        interface,
                        modport,
                        dimensions: port
                            .dimensions
                            .iter()
                            .map(|dimension| file.span(dimension.tokens))
                            .collect::<Converted<_>>()?,
                    })
                })
                .transpose()?;
            ports.push(PortDecl {
                name,
                interface,
                writes,
            });
        }
        Ok(Self {
            scope: handle,
            name: tree.module_key(unit).to_owned(),
            file: file_index,
            span: file.unit_span(unit)?,
            ports,
        })
    }
}

/// Declaration bindings and port directions, independent of rewritten source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeInterfacePlan {
    /// A hierarchical caller may reach a port that its module never uses.
    /// A modport exposes only the names it imports, excluding helpers.
    pub(super) modport_imports: HashMap<String, HashMap<String, HashSet<String>>>,
    /// The embedding hierarchy cannot represent references across its
    /// language boundary. Keep ordinary input connections in that case.
    pub external_hierarchy: bool,
    /// Local interface instantiations and the declarations of their actual ports.
    pub(crate) interface_dependencies: HashMap<String, HashMap<BodyId, HashSet<BodyId>>>,
    /// Configured child cells of each path-specific parent specialization.
    pub(crate) configured_children: HashMap<String, HashMap<(BodyId, usize), String>>,
    /// Configuration parameter rules keyed by the authored cell or a bound parent's child.
    pub(crate) cell_parameters: HashMap<String, configuration_parameters::Assignments>,
    pub(crate) instance_parameters:
        HashMap<String, HashMap<(BodyId, usize), Option<configuration_parameters::Assignments>>>,
    pub root_names: HashMap<String, String>,
    pub modules: HashMap<String, NativeModulePlan>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeModulePlan {
    pub original: String,
    pub ports: Vec<NativePortPlan>,
    /// Child instance identifier offsets and their bound module names.
    pub children: HashMap<(BodyId, usize), String>,
}

impl NativeModulePlan {
    pub(super) fn is_port_parameter(&self, name: &str) -> bool {
        self.ports.iter().any(|port| {
            name.strip_prefix(&port.name)
                .is_some_and(|rest| rest.starts_with('$'))
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativePortPlan {
    pub array_rank: usize,
    pub functions: Vec<String>,
    pub all_members: Vec<String>,
    pub name: String,
    pub interface: String,
    /// The modport selected in the declaration or at the connection.
    pub modport: Option<String>,
    pub members: Vec<(String, PortDirection)>,
    pub parameters: Vec<String>,
    pub type_parameters: Vec<String>,
}

pub fn plan_interfaces(
    sources: &[(&str, &Path)],
    bindings: &[(String, String, Vec<(String, String)>)],
) -> Converted<NativeInterfacePlan> {
    plan_interfaces_with_member_paths(sources, bindings).map(|(plan, _)| plan)
}

/// Original paths of flattened interface fields, indexed by bound module name.
pub type InterfaceMemberPaths = HashMap<String, HashMap<String, InterfaceMemberPath>>;

/// Provenance for a field flattened from an interface instance or instance array.
#[derive(Clone, Debug)]
pub struct InterfaceMemberPath {
    pub segments: Vec<String>,
    pub arrayed: bool,
}

impl InterfaceMemberPath {
    /// Recover element indices only for a source-declared interface array.
    pub fn restore(&self, flattened: &str) -> Option<Vec<String>> {
        let [handle, member] = self.segments.as_slice() else {
            return None;
        };
        if flattened == format!("{handle}{SEPARATOR}{member}") {
            return Some(self.segments.clone());
        }
        if !self.arrayed {
            return None;
        }
        let indexed = flattened.strip_suffix(&format!("{SEPARATOR}{member}"))?;
        let mut indices = indexed.strip_prefix(handle)?;
        if indices.is_empty() {
            return None;
        }
        while !indices.is_empty() {
            let rest = indices.strip_prefix('[')?;
            let (index, tail) = rest.split_once(']')?;
            index.parse::<i128>().ok()?;
            indices = tail;
        }
        Some(vec![indexed.to_string(), member.clone()])
    }
}

/// Build the interface plan and retain source member paths for reflection.
pub fn plan_interfaces_with_member_paths(
    sources: &[(&str, &Path)],
    bindings: &[(String, String, Vec<(String, String)>)],
) -> Converted<(NativeInterfacePlan, InterfaceMemberPaths)> {
    plan_interfaces_of_first_modules(sources, bindings, false)
}

/// The interfaces of the interface instances that the modules of `file`
/// connect to generic interface ports of their children, `generic` holding
/// the children with such ports. The connections are those elaboration
/// sees ([`connections`]), and an actual names the instance of the innermost
/// generate scope around it that declares one by that name, as the plan
/// resolves handles.
fn generic_actual_interfaces(
    file: &File<'_>,
    interface_names: &HashSet<String>,
    generic: &HashMap<String, ModuleDecl>,
) -> Converted<HashSet<String>> {
    let native = file.syntax_tree.declarations();
    let mut interfaces = HashSet::default();
    for (_, unit) in roots(&file.syntax_tree)? {
        if unit.kind != native::UnitKind::Module {
            continue;
        }
        let module = file.unit_span(unit)?;
        let blocks = block_spans(unit, file)?;
        let mut handles = Handles::default();
        let mut actuals = Vec::new();
        for id in body_items(unit, native)? {
            let native::BodyItemKind::Instance(instance) = native.body_item(id).kind else {
                continue;
            };
            let instantiation = native.instantiation(instance);
            let child = file.syntax_tree.instantiated_key(instantiation).to_owned();
            if interface_names.contains(&child) {
                let span = file.span(instantiation.tokens)?;
                let scope = blocks
                    .iter()
                    .filter(|block| block.0 <= span.0 && span.1 <= block.1)
                    .min_by_key(|block| block.1 - block.0)
                    .copied()
                    .unwrap_or(module);
                for instance in &instantiation.instances {
                    handles.insert(
                        native_name(&instance.name),
                        scope,
                        Handle {
                            declaration: Some(id),
                            interface: child.clone(),
                            port: None,
                            arrayed: !instance.dimensions.is_empty(),
                        },
                    );
                }
                continue;
            }
            let Some(child) = generic.get(&child) else {
                continue;
            };
            for instance in &instantiation.instances {
                for (formal, connection) in connections(instance, child, file, true)? {
                    let generic_port = child
                        .port(&formal)
                        .and_then(|port| port.interface.as_ref())
                        .is_some_and(|port| port.interface.is_none());
                    if !generic_port {
                        continue;
                    }
                    if let Some((actual, span)) = connection.interface_actual(&formal, file)? {
                        actuals.push((actual.handle, span));
                    }
                }
            }
        }
        interfaces.extend(
            actuals
                .iter()
                .filter_map(|(name, span)| handles.at(name, *span))
                .map(|handle| handle.interface.clone()),
        );
    }
    Ok(interfaces)
}

/// [`plan_interfaces_with_member_paths`], with only the first declaration
/// of a module declared twice when `first_modules`
/// ([`crate::AnalysisOptions::first_duplicate_module`]).
pub fn plan_interfaces_of_first_modules(
    sources: &[(&str, &Path)],
    bindings: &[(String, String, Vec<(String, String)>)],
    first_modules: bool,
) -> Converted<(NativeInterfacePlan, InterfaceMemberPaths)> {
    let trees: Vec<_> = crate::source_tree::parse_units(sources, first_modules)?
        .into_iter()
        .zip(sources)
        .map(|((tree, _), (code, _))| (*code, tree))
        .collect();
    let sources = trees
        .iter()
        .map(|(code, tree)| (*code, tree))
        .collect::<Vec<_>>();
    plan_interfaces_from_trees(&sources, bindings)
}

/// A class declared in an interface belongs to each instance (IEEE
/// 1800-2023 25.3), which the shared class declaration cannot represent:
/// its methods would read the members of one instance for every instance.
/// Reject it in every elaboration, as [`InterfaceDecl::collect_item`] does
/// for the interfaces a structural plan collects; without this check an
/// interface with ports that no module port names escaped that rejection
/// and its class silently read the first instance's members.
fn reject_class_declared_in_interface(
    unit: &native::Unit,
    native: &native::Declarations,
) -> Converted<()> {
    for id in body_items(unit, native)? {
        let item = native.body_item(id);
        let native::BodyItemKind::Unconverted { category, .. } = &item.kind else {
            continue;
        };
        if category != "class" {
            continue;
        }
        if native.covergroups.iter().any(|covergroup| {
            item.tokens.start <= covergroup.tokens.start && covergroup.tokens.end <= item.tokens.end
        }) {
            return Err(unsupported(
                "covergroup embedded in a class declared in an interface (IEEE 1800-2023 19.4, 25.3)",
            ));
        }
        return Err(unsupported(format!(
            "task, class, or verification declaration in interface `{}`",
            native_name(&unit.name)
        )));
    }
    Ok(())
}

pub(crate) fn plan_interfaces_from_trees(
    sources: &[(&str, &SyntaxTree)],
    bindings: &[(String, String, Vec<(String, String)>)],
) -> Converted<(NativeInterfacePlan, InterfaceMemberPaths)> {
    // Local interface instances are bound from their original declarations by
    // interface_binding. A structural plan is needed only for module interface
    // ports; collecting full contracts here rejects ordinary interface ports.
    let mut interface_names = HashSet::default();
    let mut contract_names = HashSet::default();
    let mut module_names = HashSet::default();
    // The modules with generic interface ports.
    let mut generic_modules = Vec::new();
    for (index, (_, tree)) in sources.iter().enumerate() {
        let native = tree.declarations();
        for (handle, unit) in roots(tree)? {
            let name = tree.module_key(unit).to_owned();
            match unit.kind {
                native::UnitKind::Interface => {
                    reject_class_declared_in_interface(unit, native)?;
                    // Check clocking and ref modports even if a virtual
                    // handle is the only user of the interface.
                    let check_modport = unit.items.iter().any(|&item| {
                        let native::BodyItemKind::Modport(id) = native.body_item(item).kind else {
                            return false;
                        };
                        native.modport_declaration(id).modports.iter().any(|view| {
                            view.ports.iter().any(|port| {
                                matches!(
                                    port,
                                    native::ModportPorts::Clocking(_)
                                        | native::ModportPorts::Members {
                                            direction: native::Direction::Ref,
                                            ..
                                        }
                                )
                            })
                        })
                    });
                    if unit.ports.is_empty() || check_modport {
                        contract_names.insert(name.clone());
                    }
                    if !interface_names.insert(name.clone()) || module_names.contains(&name) {
                        return Err(AnalyzerError::DuplicateModule { name });
                    }
                }
                native::UnitKind::Module | native::UnitKind::Program => {
                    if interface_names.contains(&name) {
                        return Err(AnalyzerError::DuplicateModule { name });
                    }
                    module_names.insert(name.clone());
                }
                _ => continue,
            }
            for port in &unit.ports {
                if port.direction.is_some() || port.net_type.is_some() || port.variable {
                    continue;
                }
                if let Some(id) = port.data_type {
                    match &native.data_type(id).kind {
                        native::DataTypeKind::Interface {
                            name: Some(name), ..
                        } => {
                            contract_names.insert(native_name(name));
                        }
                        native::DataTypeKind::Interface { name: None, .. } => {
                            generic_modules.push((index, handle));
                        }
                        native::DataTypeKind::Named(path) if path.len() == 1 => {
                            contract_names.insert(native_name(&path[0].name));
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    // Without interface declarations or generic ports there is no plan to
    // build. Avoid indexing every token and identifier in ordinary RTL.
    if interface_names.is_empty() && generic_modules.is_empty() {
        return Ok((NativeInterfacePlan::default(), HashMap::default()));
    }
    let files = sources
        .iter()
        .map(|(code, tree)| File::of_tree(code, (*tree).clone()))
        .collect::<Vec<_>>();
    for (_, _, supplied) in bindings {
        contract_names.extend(supplied.iter().map(|(_, interface)| interface.clone()));
    }
    // A generic interface port takes the interface of the instance connected
    // to it (IEEE 1800-2023 25.3.3), which no port type names.
    if !generic_modules.is_empty() {
        let mut generic = HashMap::default();
        for (index, handle) in generic_modules {
            let module = ModuleDecl::collect(handle, index, &files[index], &|name| {
                interface_names.contains(name)
            })?;
            generic.insert(module.name.clone(), module);
        }
        for file in &files {
            contract_names.extend(generic_actual_interfaces(file, &interface_names, &generic)?);
        }
    }
    let design = if !module_names.is_empty() {
        // Ordinary module contracts still need planning when local interfaces
        // have ports. Collect those contracts independently of native locals.
        Design::collect_selected(&files, Some(&contract_names))?
    } else {
        Design::collect(&files)?
    };
    let mut expansions = Expansions::default();
    let expansions = &mut expansions;
    let mut result = NativeInterfacePlan::default();
    let mut reflected_paths = HashMap::default();
    if design.interfaces.is_empty() {
        return Ok((result, reflected_paths));
    }
    // Every typed module can be a root. A generic module gets its
    // interface type from an actual or an explicit binding (25.3.3).
    let mut queue = design
        .modules
        .values()
        .filter(|module| !module.has_generic_port())
        .map(|module| (module.name.clone(), Vec::<PortBinding>::new()))
        .collect::<Vec<_>>();
    // A port can get its modport from the connection (25.5). Let its
    // parent enqueue it with that view: speculatively expanding an
    // unrestricted view could reject a write in a task or generate block.
    // Only a parent that can itself be planned can supply a view.
    let instantiated = design.instantiated_modules(
        queue
            .iter()
            .map(|(name, _)| name.as_str())
            .chain(bindings.iter().map(|(_, name, _)| name.as_str())),
    )?;
    queue.retain(|(name, _)| {
        !instantiated.contains(name.as_str())
            || !design.modules[name].ports.iter().any(|port| {
                port.interface
                    .as_ref()
                    .is_some_and(|port| port.modport.is_none())
            })
    });
    for (alias, name, supplied) in bindings {
        let Some(module) = design.modules.get(name) else {
            continue;
        };
        let mut generic = Vec::new();
        for (port, interface) in supplied {
            let declared = module
                .port(port)
                .and_then(|port| port.interface.as_ref())
                .ok_or_else(|| {
                    unsupported(format!("`{port}` of `{name}` is not an interface port"))
                })?;
            if let Some(expected) = &declared.interface {
                if expected != interface {
                    return Err(unsupported(format!(
                        "interface `{interface}` connected to `{name}.{port}` of type `{expected}`"
                    )));
                }
            } else {
                generic.push(PortBinding {
                    formal: port.clone(),
                    interface: interface.clone(),
                    modport: None,
                });
            }
        }
        generic.sort();
        let bound = if generic.is_empty() {
            name.clone()
        } else {
            clone_module_name(name, &generic)
        };
        result.root_names.insert(alias.clone(), bound);
        queue.push((name.clone(), generic));
    }
    while let Some((name, bindings)) = queue.pop() {
        let bound_name = if bindings.is_empty() {
            name.clone()
        } else {
            clone_module_name(&name, &bindings)
        };
        if result.modules.contains_key(&bound_name) {
            continue;
        }
        let module = &design.modules[&name];
        let file = &files[module.file];
        let declaration = design.module_unit(module)?;
        let native = file.syntax_tree.declarations();
        let items = body_items(declaration, native)?;
        let mut handles = Handles::default();
        let mut ports = Vec::new();
        for port in &module.ports {
            let Some(declared) = &port.interface else {
                continue;
            };
            let interface = declared
                .interface
                .as_ref()
                .or_else(|| {
                    bindings
                        .iter()
                        .find(|binding| binding.formal == port.name)
                        .map(|binding| &binding.interface)
                })
                .ok_or_else(|| {
                    unsupported(format!(
                        "generic interface port `{}` of module `{name}` without a binding",
                        port.name
                    ))
                })?;
            let expansion =
                design.expansion(expansions, &name, &port.name, interface, &bindings)?;
            let uses = design.module_uses(&name, (&port.name, interface), &bindings)?;
            let declaration = &design.interfaces[interface];
            for (handle, member, _) in &uses.references {
                if handle != &port.name {
                    continue;
                }
                if declaration.member(member).is_some()
                    && expansion
                        .accessible
                        .as_ref()
                        .is_some_and(|members| !members.contains_key(member))
                {
                    return Err(unsupported(format!(
                        "access of `{handle}.{member}`, which the modport of port `{handle}` does not list"
                    )));
                }
                if declaration.function(member).is_some()
                    && expansion
                        .callable
                        .as_ref()
                        .is_some_and(|functions| !functions.contains(member))
                {
                    return Err(unsupported(format!(
                        "call of `{handle}.{member}`, which the modport of port `{handle}` does not import"
                    )));
                }
            }
            handles.insert(
                port.name.clone(),
                module.span,
                Handle {
                    declaration: None,
                    interface: interface.clone(),
                    port: Some(expansion.clone()),
                    arrayed: !declared.dimensions.is_empty(),
                },
            );
            let modport = declared.selected_modport(&port.name, &bindings);
            if let (Some(view), Some(imports)) = (modport, &expansion.callable) {
                result
                    .modport_imports
                    .entry(interface.clone())
                    .or_default()
                    .entry(view.clone())
                    .or_insert_with(|| imports.clone());
            }
            ports.push(NativePortPlan {
                array_rank: declared.dimensions.len(),
                functions: expansion.functions.clone(),
                all_members: design.interfaces[interface]
                    .members
                    .iter()
                    .map(|member| member.name.clone())
                    .collect(),
                name: port.name.clone(),
                interface: interface.clone(),
                modport: modport.cloned(),
                members: expansion
                    .members
                    .iter()
                    .map(|(name, direction)| {
                        (
                            name.clone(),
                            // A ref member is a writable alias even when the
                            // only mutation is a method call (e.g. push_back).
                            match direction {
                                _ if expansion.references.contains(name) => PortDirection::Ref,
                                Direction::Input => PortDirection::Input,
                                Direction::Output => PortDirection::Output,
                            },
                        )
                    })
                    .collect(),
                type_parameters: design.interfaces[interface].type_parameters.clone(),
                parameters: design.interfaces[interface]
                    .parameters
                    .iter()
                    .map(|parameter| parameter.name.clone())
                    .collect(),
            });
        }
        let blocks = block_spans(declaration, file)?;
        for id in &items {
            let native::BodyItemKind::Instance(instance) = native.body_item(*id).kind else {
                continue;
            };
            let instantiation = native.instantiation(instance);
            let interface = file.syntax_tree.instantiated_key(instantiation).to_owned();
            if !design.interfaces.contains_key(&interface) {
                continue;
            }
            let span = file.span(instantiation.tokens)?;
            let parameter_names = &design.interfaces[&interface].parameter_order;
            let mut supplied = HashSet::default();
            for (name, _) in
                parameter_overrides(instantiation.parameters.as_deref(), parameter_names, file)?
            {
                if !parameter_names.contains(&name) {
                    return Err(AnalyzerError::UnknownInterfaceParameter {
                        interface: interface.clone(),
                        name,
                    });
                }
                if !supplied.insert(name.clone()) {
                    return Err(AnalyzerError::DuplicateInterfaceParameterOverride {
                        interface: interface.clone(),
                        name,
                    });
                }
            }

            let scope = blocks
                .iter()
                .filter(|block| block.0 <= span.0 && span.1 <= block.1)
                .min_by_key(|block| block.1 - block.0)
                .copied()
                .unwrap_or(module.span);
            for instance in &instantiation.instances {
                if !design.interfaces[&interface].has_ports {
                    check_no_connections(instance, &interface)?;
                }
                let handle = native_name(&instance.name);
                handles.insert(
                    handle,
                    scope,
                    Handle {
                        declaration: Some(*id),
                        interface: interface.clone(),
                        port: None,
                        arrayed: !instance.dimensions.is_empty(),
                    },
                );
            }
        }
        for reference in
            file.handle_references(module.span, |name| handles.by_name.contains_key(name))
        {
            // This token scan also finds ordinary ports and variables with
            // the same spelling as a handle in a different generate scope.
            // Leave those names to normal name resolution (27.3).
            let Some(handle) = handles.at(&reference.handle, reference.span) else {
                continue;
            };
            if let Some((member, _)) = reference.item
                && design.interfaces[&handle.interface]
                    .function(&member)
                    .is_some()
                && handle.arrayed
                && reference.selects.is_none()
            {
                return Err(AnalyzerError::InvalidInterfaceSelection {
                    detail: format!(
                        "call of a function of the unselected interface array `{}`",
                        reference.handle
                    ),
                });
            }
        }
        let mut children = HashMap::default();
        let mut dependencies = HashMap::<BodyId, HashSet<BodyId>>::default();
        for id in &items {
            let native::BodyItemKind::Instance(instance) = native.body_item(*id).kind else {
                continue;
            };
            let instantiation = native.instantiation(instance);
            let child_name = file.syntax_tree.instantiated_key(instantiation).to_owned();
            let Some(child) = design.modules.get(&child_name) else {
                continue;
            };
            if !child.has_interface_ports() {
                continue;
            }
            for (index, instance) in instantiation.instances.iter().enumerate() {
                let mut child_bindings = Vec::new();
                let mut connected = Vec::new();
                for (formal, actual) in connections(instance, child, file, true)? {
                    let Some(port) = child.port(&formal).and_then(|port| port.interface.as_ref())
                    else {
                        continue;
                    };
                    let (actual, span) =
                        actual.interface_actual(&formal, file)?.ok_or_else(|| {
                            unsupported(format!(
                                "missing interface actual of `{child_name}.{formal}`"
                            ))
                        })?;
                    let handle = handles.at(&actual.handle, span).ok_or_else(|| {
                        unsupported(format!("unknown interface handle `{}`", actual.handle))
                    })?;
                    if let Some(actual) = handle.declaration
                        && design.module_unit(child)?.kind == native::UnitKind::Interface
                    {
                        dependencies.entry(*id).or_default().insert(actual);
                    }
                    if handle.arrayed && actual.selects.is_none() && port.dimensions.is_empty() {
                        return Err(unsupported(format!(
                            "whole interface array `{}` connected to scalar port `{formal}`",
                            actual.handle
                        )));
                    }
                    if let Some(expected) = &port.interface
                        && expected != &handle.interface
                    {
                        return Err(unsupported(format!(
                            "interface type mismatch at `{child_name}.{formal}`"
                        )));
                    }
                    if let (Some(selected), Some(declared)) = (&actual.modport, &port.modport)
                        && selected != declared
                    {
                        return Err(unsupported(format!(
                            "modport mismatch at `{child_name}.{formal}`"
                        )));
                    }
                    if let Some(binding) = port.binding(&formal, &handle.interface, &actual) {
                        child_bindings.push(binding);
                    }
                    connected.push((formal, actual, handle, port));
                }
                // Compute every expansion with the same complete set of
                // bindings, including those of later sibling ports.
                child_bindings.sort();
                // Check the child's own accesses before restricting an
                // unqualified connection to the forwarding port's view.
                // Keep the diagnostic at the boundary that denies access.
                let mut forwarded = Vec::new();
                for (formal, actual, handle, port) in connected {
                    let child_expansion = design.expansion(
                        expansions,
                        &child_name,
                        &formal,
                        &handle.interface,
                        &child_bindings,
                    )?;
                    if let Some(parent) = &handle.port {
                        let inherited = module
                            .port(&actual.handle)
                            .and_then(|port| port.interface.as_ref())
                            .and_then(|port| port.selected_modport(&actual.handle, &bindings));
                        for (member, direction) in &child_expansion.members {
                            // A plain port has every member, even private storage
                            // of DPI wrappers the child never uses. Only direct
                            // reads and drives require access through the view.
                            if inherited.is_some()
                                && *direction == Direction::Input
                                && !child_expansion.direct.contains_key(member)
                            {
                                continue;
                            }
                            match parent.connection_direction(&child_expansion, member) {
                                None => {
                                    return Err(unsupported(format!(
                                        "port `{formal}` of `{child_name}` needs member `{member}`, which port `{}` of `{name}` does not expose",
                                        actual.handle
                                    )));
                                }
                                Some(Direction::Input) if *direction == Direction::Output => {
                                    return Err(unsupported(format!(
                                        "port `{formal}` of `{child_name}` drives member `{member}`, an input of port `{}` of `{name}`",
                                        actual.handle
                                    )));
                                }
                                _ => {}
                            }
                        }
                        // A port already denotes its selected view. Reject a
                        // second selection or a different declared modport
                        // after reporting any specific direction error.
                        if let Some(view) = inherited {
                            if actual.modport.is_some()
                                || port.modport.as_ref().is_some_and(|name| name != view)
                            {
                                return Err(unsupported(format!(
                                    "modport mismatch at `{child_name}.{formal}`"
                                )));
                            }
                            if port.modport.is_some() {
                                continue;
                            }
                            forwarded.push(PortBinding {
                                formal,
                                interface: handle.interface.clone(),
                                modport: Some(view.clone()),
                            });
                        }
                    }
                }
                // Preserve the selected modport on the specialized child,
                // replacing the type-only binding of a generic port (25.5).
                if !forwarded.is_empty() {
                    child_bindings.retain(|b| !forwarded.iter().any(|f| f.formal == b.formal));
                    child_bindings.extend(forwarded);
                    child_bindings.sort();
                }
                let child_alias = clone_module_name(&child_name, &child_bindings);
                children.insert((*id, index), child_alias);
                queue.push((child_name.clone(), child_bindings));
            }
        }
        let mut member_paths = HashMap::default();
        for (handle_name, declarations) in &handles.by_name {
            for (_, handle) in declarations {
                let interface = &design.interfaces[&handle.interface];
                for member in interface
                    .members
                    .iter()
                    .map(|member| &member.name)
                    .chain(&interface.reflected_parameters)
                {
                    member_paths.insert(
                        format!("{handle_name}{SEPARATOR}{member}"),
                        InterfaceMemberPath {
                            segments: vec![handle_name.clone(), member.clone()],
                            arrayed: handle.arrayed,
                        },
                    );
                }
            }
        }
        reflected_paths.insert(bound_name.clone(), member_paths);
        if !dependencies.is_empty() {
            result
                .interface_dependencies
                .insert(name.clone(), dependencies);
        }
        result.modules.insert(
            bound_name,
            NativeModulePlan {
                original: name,
                ports,
                children,
            },
        );
    }
    Ok((result, reflected_paths))
}

#[cfg(test)]
mod file_offsets_tests {
    use super::*;

    #[test]
    fn a_foreign_bind_type_at_the_same_offset_does_not_hide_an_interface_read() {
        let target = "interface bus; logic value; endinterface
            module unit(bus b, output logic result); assign result = b.value; endmodule";
        let offset = target.find("b.value").unwrap();
        let prefix = "bind unit ";
        let bind = format!(
            "{}{prefix}probe instance_name(); module probe; endmodule",
            " ".repeat(offset - prefix.len())
        );
        let sources = [
            (target, Path::new("unit.sv")),
            (bind.as_str(), Path::new("bind.sv")),
        ];
        let trees = crate::source_tree::parse_units(&sources, false).unwrap();
        let (tree, _) = trees.into_iter().next().unwrap();
        let file = File::of_tree(target, tree);
        let reads = file.handle_references((offset, target.len()), |name| name == "b");
        assert_eq!(reads.len(), 1);
        assert_eq!(reads[0].item.as_ref().unwrap().0, "value");
    }
}
