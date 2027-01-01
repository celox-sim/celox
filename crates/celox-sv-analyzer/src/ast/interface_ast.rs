//! Native interface scope analysis and public type contracts.
use super::*;

pub(super) type ActiveInstance = (
    std::path::PathBuf,
    String,
    HashMap<String, ConstExpr>,
    Vec<(String, Type)>,
);
/// The last port view consisting entirely of typedefs. Elements of the same
/// interface array commonly receive the same such view. Its typedefs and
/// parameters have no instance-local executable bodies or storage.
pub(super) struct TypeInterfaceView {
    tree: SyntaxTree,
    values: HashMap<String, ConstExpr>,
    imported: Arc<scope::ScopeSymbols>,
    functions: const_functions::ConstantFunctions,
    enclosing: Arc<Vec<ActiveInstance>>,
    scope: Option<Arc<str>>,
    declarations_only: bool,
    sites: usize,
    module: Module,
}

/// Analyze the original interface body and retain its symbols for the scope
/// that instantiates it. The structural view borrows every token's original
/// source location, including the lexical time scope of processes/functions.
pub(super) fn analyze(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    path: &Path,
    packages: &packages::Packages,
    bindings: interface_binding::Bindings<'_>,
    interfaces: &ModuleInterfaces,
    declarations_only: bool,
    outward: &[HierarchicalSignal],
) -> Converted<Module> {
    let unit = tree.root_unit()?;
    let type_view = tree.interface_instance.is_none()
        && outward.is_empty()
        && unit.ports.is_empty()
        && bindings.types.is_empty()
        && session.virtual_interfaces.is_none()
        && !session.foreign.has_templates()
        && session.classes.is_empty()
        && tree.declarations().classes.is_empty()
        && unit.items.iter().all(|id| {
            matches!(
                tree.declarations().body_item(*id).kind,
                celox_sv_syntax::BodyItemKind::TypeAlias(_)
                    | celox_sv_syntax::BodyItemKind::PackageBinding(_)
            )
        });
    if type_view
        && let Some(view) = &session.type_interface
        && std::ptr::eq(tree.declarations(), view.tree.declarations())
        && tree.scope_handle() == view.tree.scope_handle()
        && *bindings.values == view.values
        && Arc::ptr_eq(&tree.imported, &view.imported)
        && tree.functions.same(&view.functions)
        && tree.active_interfaces == view.enclosing
        && session.scope == view.scope
        && declarations_only == view.declarations_only
    {
        session.next_call_site += view.sites;
        return Ok(view.module.clone());
    }
    // The first pass needs a scope even for types used by the parameters
    // themselves. The declarations are rebound with their resolved values.
    let values = bindings.values;
    let scope = source::analysis_scope(
        &instances::normalize_identifier(&tree.root_name()?),
        values,
        bindings.types,
        &[],
        None,
        &mut session.types,
    );
    let parent_scope = session.scope.replace(scope);
    let first_site = session.next_call_site;
    // What the body binds of its covergroup types is of this instance.
    let outer = session.enter_interface_body();
    let module = analyze_body(
        tree,
        session,
        path,
        packages,
        bindings,
        interfaces,
        declarations_only,
        outward,
    );
    session.leave_interface_body(outer);
    session.scope = parent_scope;
    if type_view && let Ok(module) = &module {
        session.type_interface = Some(TypeInterfaceView {
            tree: tree.syntax_tree.clone(),
            values: values.clone(),
            imported: tree.imported.clone(),
            functions: tree.functions.clone(),
            enclosing: tree.active_interfaces.clone(),
            scope: session.scope.clone(),
            declarations_only,
            sites: session.next_call_site - first_site,
            module: module.clone(),
        });
    }
    module
}

fn analyze_body(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    path: &Path,
    packages: &packages::Packages,
    bindings: interface_binding::Bindings<'_>,
    interfaces: &ModuleInterfaces,
    declarations_only: bool,
    outward: &[HierarchicalSignal],
) -> Converted<Module> {
    let mut imported = imports::imported_symbols(tree, packages, packages.unit(path))?;
    imported.declarations_only = declarations_only;
    // The hierarchical names of the body that the scope instantiating it
    // resolved (IEEE 1800-2023 23.8) read and write the signals of that
    // scope they denote, which it declares.
    for signal in outward {
        for path in &signal.paths {
            imported
                .interface_members
                .insert(path.clone(), signal.name.clone());
        }
        imported.state_signals.push(Signal {
            is_const: false,
            name: signal.name.clone(),
            r#type: signal.bound_type(&mut session.types),
            is_net: signal.is_net,
            unresolved_net: false,
            net_resolution: NetResolution::Wire,
            net_drive: NetDrive::None,
            net_kind: NetKind::Wire,
            package_variable: None,
            hierarchical: signal.paths.first().cloned(),
            shared_process_control: false,
            clocking_input: None,
            force_control: None,
            site: None,
        });
    }
    let name = tree.root_name()?;
    let overrides = bindings.values;
    let types = bindings.types;
    imported.type_parameter_bindings = type_parameters::bind(tree, types, bindings.plan)?;
    let instance = (
        path.to_path_buf(),
        name.clone(),
        overrides.clone(),
        types.to_vec(),
    );
    if tree.active_interfaces.len() >= 64 {
        return Err(unsupported("interface instance nesting exceeds 64 levels"));
    }
    if tree.active_interfaces.contains(&instance) {
        return Err(unsupported(format!(
            "recursive interface instantiation `{name}`"
        )));
    }
    let mut active = (*tree.active_interfaces).clone();
    active.push(instance);
    let tree = &AnalysisContext {
        active_interfaces: Arc::new(active),
        ..tree.clone()
    };
    let timed = AnalysisContext {
        timescale: timescales::for_tree(packages.timescales.clone(), tree)?,
        ..tree.clone()
    };
    let tree = &timed;
    let lookup = InterfaceLookup {
        configured: None,
        // The same program prototypes are visible through another
        // level of interface instances (24.3).
        local: &ModuleInterfaces::default(),
        extra: interfaces,
    };
    let nested = interface_binding::analyze_module(
        tree,
        session,
        path,
        packages,
        bindings,
        &lookup,
        imported.clone(),
    )?;
    let mut module = if let Some(module) = nested {
        module
    } else {
        Module::from_scope_with_symbols(
            tree,
            session,
            &name,
            overrides,
            &lookup,
            Arc::new(imported),
            true,
        )?
    };
    let symbols = module.symbols.as_mut().unwrap();
    // Binding code in the instance's host must still call the original
    // compilation unit's functions and refer to its variables (3.12.1).
    if let Some(unit) = packages.unit(path) {
        unit.bind_interface(&mut symbols.aliases);
    }
    let mut parameters = module.imported_parameters.clone();
    parameters.extend(
        symbols
            .parameters
            .iter()
            .filter(|parameter| {
                !module
                    .imported_parameters
                    .iter()
                    .any(|imported| imported.name == parameter.name)
            })
            .cloned(),
    );
    symbols.parameters = parameters;
    let mut tree = tree.with_functions(module.constant_functions.clone());
    // Output lvalues can name members of nested instances (14.5).
    if !tree.declarations().clockings.is_empty() && !symbols.interface_members.is_empty() {
        let scope = Arc::make_mut(&mut tree.imported);
        scope
            .interface_members
            .extend(symbols.interface_members.clone());
        scope
            .interface_arrays
            .extend(symbols.interface_arrays.clone());
    }
    symbols.clocking_outputs.extend(clocking::interface_outputs(
        &tree,
        session,
        &symbols.const_env,
        &symbols.type_aliases,
        &module.signals,
        &module.ports,
        |_| symbols.parameter_values.clone(),
    )?);
    Ok(module)
}

/// Properties the ports of the interface signature do not retain.
pub(super) struct SignatureMembers {
    pub(super) signatures: HashMap<String, virtual_interface_calls::Signature>,
    pub(super) member_types: HashMap<String, Type>,
    pub(super) clocking_outputs: clocking::InterfaceOutputs,
}

/// What analyzing the signature of an interface again takes, for a
/// specialization of it: the interface's declarations and the symbols it
/// imports. Only signatures borrowing signals from nested instances
/// retain their source definitions (see [`specialize`]).
pub(super) struct SignatureSource {
    // A specialization must rebind inner instances with its own
    // parameter values when an input expression can name their signals.
    nested: Option<(std::path::PathBuf, Arc<packages::Packages>)>,
    tree: SyntaxTree,
    /// The types the signature was analyzed in, which the imported symbols
    /// are bound in: a specialization is analyzed in a copy of them, apart
    /// from the analysis that names it.
    types: semantic_types::TyTable,
    imported: scope::ScopeSymbols,
    timescale: Arc<timescales::QueryContext>,
    name: String,
    members: Vec<String>,
    names: HashSet<String>,
}

impl std::fmt::Debug for SignatureSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignatureSource")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl SignatureSource {
    fn new(
        tree: &SyntaxTree,
        path: &Path,
        packages: &Arc<packages::Packages>,
        name: String,
        members: &[String],
        names: &HashSet<String>,
    ) -> Converted<Self> {
        let nested = tree
            .body_membership()?
            .iter()
            .any(|id| {
                matches!(
                    tree.declarations().body_item(*id).kind,
                    celox_sv_syntax::BodyItemKind::Instance(_)
                )
            })
            .then(|| (path.to_path_buf(), packages.clone()));
        let tree = tree.clone();
        let context = AnalysisContext::unspecialized(&tree);
        let imported = imports::imported_symbols(&context, packages, packages.unit(path))?;
        let timescale = timescales::for_tree(packages.timescales.clone(), &context)?;
        Ok(Self {
            nested,
            tree,
            types: semantic_types::TyTable::default(),
            imported,
            timescale,
            name,
            members: members.to_vec(),
            names: names.clone(),
        })
    }
}

/// The signature of the specialization of the interface `source` declares
/// whose parameter value assignment `overrides` gives, its parameters
/// evaluated as any instance's are (IEEE 1800-2023 23.10, 25.9): its
/// declarations alone, which the members are, without the bodies of its
/// processes and subroutines.
pub(super) fn specialize(
    source: &SignatureSource,
    overrides: &HashMap<String, ConstExpr>,
) -> Converted<(crate::ir::Module, SignatureMembers)> {
    let mut session = Session {
        types: source.types.clone(),
        ..Session::default()
    };
    signature_from(&mut session, source, overrides, true)
}

/// The signature of the interface `tree` declares, analyzed with the types,
/// specializations and call sites of `design`, the design of `packages`,
/// which the declarations it imports refer to.
pub(super) fn signature(
    tree: &SyntaxTree,
    path: &Path,
    packages: &Arc<packages::Packages>,
    design: &mut packages::Design,
    name: String,
    members: &[String],
    names: &HashSet<String>,
) -> Converted<(crate::ir::Module, SignatureMembers, SignatureSource)> {
    let mut attempt = |declarations_only: bool| {
        let mut session = Session::with_packages(packages, design);
        let signature = signature_in(
            &mut session,
            tree,
            path,
            packages,
            name.clone(),
            members,
            names,
            declarations_only,
        );
        session.restore(design);
        signature.map(|(module, properties, mut source)| {
            source.types = design.types.clone();
            (module, properties, source)
        })
    };
    // A hierarchical name in a body is resolved where the body runs: from
    // the parent of each instance (IEEE 1800-2023 23.8), or, for a task or
    // function called through a virtual interface, from that of each
    // instance once the hierarchy is elaborated. The signature declares no
    // body, so it takes the declarations alone.
    match attempt(false) {
        Err(error) if hierarchical_reference(&error) => attempt(true),
        signature => signature,
    }
}

/// Whether `error` is a hierarchical name that the scope does not resolve.
pub(super) fn hierarchical_reference(error: &AnalyzerError) -> bool {
    match error {
        AnalyzerError::HierarchicalReference { .. } => true,
        AnalyzerError::WithWarnings { error, .. } | AnalyzerError::WithLocation { error, .. } => {
            hierarchical_reference(error)
        }
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn signature_in(
    session: &mut Session,
    tree: &SyntaxTree,
    path: &Path,
    packages: &Arc<packages::Packages>,
    name: String,
    members: &[String],
    names: &HashSet<String>,
    declarations_only: bool,
) -> Converted<(crate::ir::Module, SignatureMembers, SignatureSource)> {
    let source = SignatureSource::new(tree, path, packages, name, members, names)?;
    let (module, properties) =
        signature_from(session, &source, &HashMap::default(), declarations_only)?;
    Ok((module, properties, source))
}

fn signature_from(
    session: &mut Session,
    source: &SignatureSource,
    overrides: &HashMap<String, ConstExpr>,
    declarations_only: bool,
) -> Converted<(crate::ir::Module, SignatureMembers)> {
    let (name, members, names) = (source.name.clone(), &source.members, &source.names);
    let context = AnalysisContext::unspecialized(&source.tree);
    let context = context.child(&source.tree, overrides);
    let tree = &context;
    let mut imported = source.imported.clone();
    imported.declarations_only = declarations_only;
    let timed = AnalysisContext {
        timescale: source.timescale.clone(),
        ..tree.clone()
    };
    let tree = &timed;
    let interface = instances::normalize_identifier(&tree.root_name()?);
    session.scope = Some(source::analysis_scope(
        &interface,
        overrides,
        &[],
        &[],
        None,
        &mut session.types,
    ));
    let empty = ModuleInterfaces::default();
    let interfaces = InterfaceLookup {
        configured: None,
        local: &empty,
        extra: &empty,
    };
    let nested = if let Some((path, packages)) = &source.nested {
        let mut symbols = imported.clone();
        symbols.declarations_only = true;
        interface_binding::analyze_module(
            tree,
            session,
            path,
            packages,
            interface_binding::Bindings {
                values: overrides,
                types: &[],
                export_symbols: true,
                plan: None,
            },
            &interfaces,
            symbols,
        )?
    } else {
        None
    };
    let bound_nested = nested.is_some();
    let mut module = if let Some(module) = nested {
        module
    } else {
        Module::from_scope_with_symbols(
            tree,
            session,
            &interface,
            overrides,
            &interfaces,
            Arc::new(imported.clone()),
            true,
        )?
    };
    let symbols = module.symbols.take().expect("exported interface symbols");
    let signatures = virtual_interface_calls::signatures(&symbols);
    if bound_nested {
        // A clocking expression can name a nested instance's parameters
        // as well as its signals (14.5). Keep their specialized bindings
        // when rebuilding the public declarations.
        imported.interface_members.extend(symbols.interface_members);
        imported.interface_arrays.extend(symbols.interface_arrays);
        imported.state_signals.extend(symbols.signals);
        imported.const_env.extend(symbols.const_env);
        imported.parameters = module.imported_parameters.clone();
    }
    // Internal signal lowering freezes localparam-dependent dimensions for
    // execution. A public declaration must retain those dependencies so its
    // consumers can specialize the interface with different header values.
    let tree = &tree.importing(Arc::new(imported.clone()));
    let tree = &tree.with_functions(module.constant_functions.clone());
    let mut env = imported.const_env.clone();
    extend_const_env_with_parameters(tree, session, &mut env, &module.parameters);
    let aliases = type_aliases_from_scope_with_env(tree, session, &env)?;
    let declarations = declarations::signals_from_scope_with_declaration_ranges(
        tree, session, &env, &aliases, true,
    )?;
    // Keep enumeration and unpacked structure types in their declaring
    // specialization for virtual views, including header ports. A structure
    // contributes a non-storage root as well as its member ports.
    // The flattened ports alone do not mark
    // the root as an aggregate in another scope (7.2, 25.9).
    let member_types = module
        .ports
        .iter()
        .map(|port| (port.name.as_str(), &port.r#type))
        .chain(
            declarations
                .iter()
                .map(|signal| (signal.name(), signal.r#type())),
        )
        .filter(|(name, _)| members.iter().any(|member| member == name))
        .flat_map(|(name, ty)| {
            if ty.enumeration_in(&session.types).domain.is_some() {
                vec![(name.to_owned(), ty.clone())]
            } else if ty.unpacked_ranges().is_empty() {
                ty.structure_aggregates(name)
            } else {
                Vec::new()
            }
        })
        .collect();
    let properties = SignatureMembers {
        signatures,
        member_types,
        clocking_outputs: clocking::interface_outputs(
            tree,
            session,
            &env,
            &aliases,
            &declarations,
            &module.ports,
            |session| {
                parameter_value_env_with_imported(
                    tree,
                    session,
                    &module.parameters,
                    &env,
                    &imported,
                )
            },
        )?,
    };
    let names = names
        .iter()
        .map(|name| (name.clone(), format!("h${name}")))
        .collect::<HashMap<_, _>>();
    let rename = scope::Renamer { names: &names };
    module.name = name;
    let header_ports = module.ports.clone();
    module.ports = members
        .iter()
        .map(|name| {
            if let Some(port) = header_ports.iter().find(|port| port.name == *name) {
                return Ok(Port::new(
                    rename.name(name),
                    PortDirection::Input,
                    rename.r#type(port.r#type.clone()),
                    port.is_net,
                )
                .with_clocking_input(port.clocking_input)
                .with_unresolved_net(port.unresolved_net)
                .with_net_resolution(port.net_resolution)
                .with_net_kind(port.net_kind));
            }
            let signal = declarations
                .iter()
                .find(|signal| signal.name() == name)
                .ok_or_else(|| unsupported(format!("interface member `{name}`")))?;
            Ok(Port::new(
                rename.name(name),
                PortDirection::Input,
                rename.r#type(signal.r#type.clone()),
                signal.is_net,
            )
            .with_clocking_input(signal.clocking_input)
            .with_unresolved_net(signal.unresolved_net)
            .with_net_resolution(signal.net_resolution)
            .with_net_kind(signal.net_kind))
        })
        .collect::<Converted<_>>()?;
    module
        .signals
        .retain(|signal| !members.contains(&signal.name));
    for signal in &mut module.signals {
        signal.name = rename.name(&signal.name);
        signal.r#type = rename.r#type(signal.r#type.clone());
    }
    module.parameters = module
        .parameters
        .into_iter()
        .map(|p| rename.parameter(p))
        .collect();
    module.constant_functions = module
        .constant_functions
        .renamed(&mut |name| rename.name(name), &mut |stmt| rename.stmt(stmt));
    module.symbolic_functions = module
        .symbolic_functions
        .into_iter()
        .map(|(name, function)| (rename.name(&name), rename.function(function)))
        .collect();
    module.declaration_subroutines = module
        .declaration_subroutines
        .into_iter()
        .map(|subroutine| {
            let subroutine = subroutine.map(
                &mut Into::into,
                &mut |value| match value {
                    crate::ir::LValue::Ident(name) => LValue::Ident(name),
                    crate::ir::LValue::Select {
                        name,
                        msb,
                        lsb,
                        array_slice_width,
                        array_slice_reversed,
                        window,
                    } => LValue::Select {
                        name,
                        msb,
                        lsb,
                        array_slice_width: array_slice_width.map(|width| *width),
                        array_slice_reversed,
                        window: window.map(Into::into),
                        signed: false,
                        is_2state: false,
                    },
                },
                &mut |ty| ty.map_range_expressions(|expr| rename.const_expr(expr)),
            );
            rename
                .subroutine(subroutine)
                .map(&mut Into::into, &mut Into::into, &mut |ty| ty)
        })
        .collect();
    module.assignments.clear();
    module.comb_processes.clear();
    module.ff_processes.clear();
    module.initial_processes.clear();
    module.subroutines.clear();
    module.locals.clear();
    module.instances.clear();
    let (ir, publication) = crate::analyze::analyze_source_keeping(Source {
        modules: vec![module],
        diagnostics: Vec::new(),
        types: std::mem::take(&mut session.types),
        published: std::mem::take(&mut session.published),
    });
    session.types = publication.0;
    session.published = publication.1;
    let ir = ir?;
    let module = ir
        .modules()
        .first()
        .cloned()
        .ok_or_else(|| unsupported("interface signature"))?;
    Ok((module, properties))
}
