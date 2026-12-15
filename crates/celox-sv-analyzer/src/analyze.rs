//! Semantic analysis and elaboration entry points.

use fxhash::FxHashMap as HashMap;

use crate::{
    AnalyzerError, ast, ir,
    symbol::{ModuleTable, ParameterTable, PortTable},
};

pub fn analyze_source(source: ast::Source) -> Result<ir::Ir, AnalyzerError> {
    let warnings = source.warnings();
    let (modules, mut publication) = source.into_publication();
    crate::finish_analysis(publish(modules, &mut publication, true), warnings)
}

/// [`analyze_source`] of a source analyzed in `design`, which takes back
/// the types the analysis moved into it.
pub(crate) fn analyze_source_in(
    source: ast::Source,
    design: &mut ast::packages::Design,
) -> Result<ir::Ir, AnalyzerError> {
    let warnings = source.warnings();
    let (modules, mut publication) = source.into_publication();
    let ir = publish(modules, &mut publication, true);
    design.restore_publication(publication);
    crate::finish_analysis(ir, warnings)
}

/// [`analyze_source`] of the module of a package's state, which carries
/// only what it reaches already (see `ast::Module::keep_reached_state`),
/// with the types the source carried back, for the session that analyzed
/// it.
pub(crate) fn analyze_source_keeping(
    source: ast::Source,
) -> (Result<ir::Ir, AnalyzerError>, ast::Publication) {
    let warnings = source.warnings();
    let (modules, mut publication) = source.into_publication();
    let ir = publish(modules, &mut publication, false);
    (crate::finish_analysis(ir, warnings), publication)
}

/// The IR of `modules`, whose types are bound in those of `publication`,
/// each with only the code it reaches if `prune` (see
/// `ast::Module::reached_code`).
fn publish(
    source_modules: Vec<ast::Module>,
    publication: &mut ast::Publication,
    prune: bool,
) -> Result<ir::Ir, AnalyzerError> {
    let mut module_table = ModuleTable::default();
    let mut modules = Vec::new();
    for mut module in source_modules {
        let syntax = crate::source_tree::SourceTree::empty();
        let tree = &module.constant_context(&syntax);
        let mut lent = publication.lend();
        let session: &mut ast::Session = &mut lent;
        let id = module_table.insert(&module)?;
        let mut constants = crate::ast::ConstEnv::default();
        let mut parameter_types = HashMap::default();
        let mut parameter_signedness = HashMap::default();
        let mut parameter_literals = HashMap::default();
        let mut parameter_table = ParameterTable::default();
        let mut parameters = Vec::new();
        // Package parameters come first: the module's parameters may use them.
        let mut imported_parameters = Vec::new();
        for (imported, parameter) in module
            .imported_parameters()
            .iter()
            .map(|parameter| (true, parameter))
            .chain(
                module
                    .parameters()
                    .iter()
                    .map(|parameter| (false, parameter)),
            )
        {
            if !imported {
                parameter_table.insert(&module, parameter)?;
            }
            let value: Option<ir::ConstExpr> = parameter.value().cloned().map(Into::into);
            let (resolved_value, literal) = parameter.resolved_value_and_literal(
                tree,
                session,
                &constants,
                &parameter_types,
                &parameter_literals,
            );
            // Deferred queries must see the same symbolic binding during
            // AST-to-IR publication as during declaration collection.
            constants.insert(
                ast::unbounded_parameter_marker(parameter.name()),
                i128::from(matches!(
                    &literal,
                    Some(ast::Expr::Literal(value)) if value == "$"
                )),
            );
            let floating = parameter.floating_value(literal.as_ref(), session);
            let resolved_literal = match &literal {
                Some(ast::Expr::Literal(text)) => Some(text.clone()),
                _ => None,
            };
            if let Some(literal) = literal {
                parameter_literals.insert(parameter.name().to_string(), literal);
            } else if !imported && !parameter_literals.is_empty() {
                // A local parameter can hide an imported literal of the same name.
                parameter_literals.remove(parameter.name());
            }
            if let Some(resolved_value) = resolved_value {
                constants.insert(parameter.name().to_string(), resolved_value);
            }
            let resolved_type = parameter.resolved_type(&parameter_types);
            if let Some(r#type) = resolved_type {
                ast::insert_parameter_type_markers(&mut constants, parameter.name(), r#type);
                parameter_types.insert(parameter.name().to_string(), r#type);
                parameter_signedness.insert(parameter.name().to_string(), r#type.signed);
            }
            let parameter = ir::Parameter::new(
                parameter.name().to_string(),
                value,
                resolved_value,
                resolved_literal,
                resolved_type.map(|r#type| r#type.width),
                resolved_type.map(|r#type| r#type.signed),
                parameter.declared_width(),
                parameter.declared_signed(),
            )
            .with_declaration(
                parameter.value().map(|value| {
                    module
                        .declaration_expr(tree, session, value, &parameter_signedness)
                        .into()
                }),
                parameter
                    .packed_ranges()
                    .iter()
                    .map(|range| {
                        ir::PackedRange::new(
                            module
                                .declaration_expr(
                                    tree,
                                    session,
                                    range.left(),
                                    &parameter_signedness,
                                )
                                .into(),
                            module
                                .declaration_expr(
                                    tree,
                                    session,
                                    range.right(),
                                    &parameter_signedness,
                                )
                                .into(),
                        )
                    })
                    .collect(),
                parameter.packed_layout(tree, &constants),
                floating,
            );
            if imported {
                imported_parameters.push(parameter);
            } else {
                parameters.push(parameter);
            }
        }

        // The ranges of ports and signals name parameters of their declared
        // types.
        let type_env = ast::with_parameter_types(
            &constants,
            parameter_types
                .iter()
                .map(|(name, r#type)| (name.as_str(), r#type.width, r#type.signed)),
        );
        let mut port_table = PortTable::default();
        let mut ports = Vec::new();
        for port in module.ports() {
            port_table.insert(&module, port)?;
            ports.push(
                ir::Port::new(
                    port.name().to_string(),
                    port.direction().into(),
                    ast::ir_type(session, &tree.functions, port.r#type().clone(), &type_env),
                    port.is_net(),
                )
                .with_const(port.is_const())
                .with_unresolved_net(port.is_unresolved_net())
                .with_net_resolution(port.net_resolution())
                .with_default(
                    port.default_with_parameter_literals(&parameter_literals)
                        .map(Into::into),
                )
                .with_pattern_target(port.r#type().pattern_target(
                    &ast::const_functions::Environment {
                        constants: &constants,
                        functions: &tree.functions,
                    },
                )),
            );
        }
        let member_ports = ports
            .iter()
            .flat_map(|port| {
                port.r#type().structure_leaves().iter().map(|(member, ty)| {
                    ir::Port::new(
                        format!("{}.{member}", port.name()),
                        port.direction(),
                        ty.clone(),
                        port.is_net(),
                    )
                    .with_const(port.is_const())
                    .with_unresolved_net(port.is_unresolved_net())
                    .with_net_resolution(port.net_resolution())
                })
            })
            .collect::<Vec<_>>();
        // As with local structures, intermediate members name aggregates,
        // not storage. Keep their nominal types for `.i(port.member)` glue.
        for port in module.ports() {
            for (name, ty) in port
                .r#type()
                .structure_aggregates(port.name())
                .into_iter()
                .skip(1)
            {
                ports.push(
                    ir::Port::new(
                        name,
                        port.direction().into(),
                        ast::ir_type(session, &tree.functions, ty, &type_env),
                        port.is_net(),
                    )
                    .with_const(port.is_const())
                    .with_unresolved_net(port.is_unresolved_net())
                    .with_net_resolution(port.net_resolution()),
                );
            }
        }
        ports.extend(member_ports);
        let signals = module
            .signals()
            .iter()
            .map(|signal| {
                // A signal of a generate block takes the names of its block,
                // which may import what the module's imports hide.
                ir::Signal::new(
                    signal.name().to_string(),
                    ast::declared_ir_type(
                        session,
                        &tree.functions,
                        signal.r#type().clone(),
                        &type_env,
                    ),
                    signal.is_net(),
                )
                .with_const(signal.is_const())
                .with_unresolved_net(signal.is_unresolved_net())
                .with_net_resolution(signal.net_resolution())
                .with_package_variable(signal.package_variable())
                .with_hierarchical(signal.hierarchical())
                .with_force_control(signal.force_role())
            })
            .collect();
        let instances = module
            .instances()
            .iter()
            .map(|instance| {
                ir::Instance::new(
                    instance.module_name().to_string(),
                    instance.name().to_string(),
                    instance.parameter_names().to_vec(),
                    instance
                        .parameter_overrides()
                        .iter()
                        .map(|parameter| {
                            ir::ParameterOverride::new(
                                parameter.name().to_string(),
                                parameter.value().cloned().map(Into::into),
                                parameter.bound_type().cloned(),
                                parameter.bound_pattern().cloned(),
                            )
                        })
                        .collect(),
                    instance.condition().cloned().map(Into::into),
                    instance.port_names().to_vec(),
                    instance
                        .port_connections()
                        .iter()
                        .map(|connection| {
                            let mut port = ir::PortConnection::new(
                                connection.formal().to_string(),
                                connection.actual().to_string(),
                                connection.actual_expr().cloned().map(Into::into),
                                connection.bound_pattern().cloned(),
                                connection.array_assignment_operand().cloned(),
                            );
                            port.union_actual = connection.union_actual;
                            port
                        })
                        .collect(),
                    instance.array_range(),
                )
                .with_defparams(instance.defparams.clone())
                .with_interface_actuals(instance.interface_actuals().to_vec())
            })
            .collect();
        let reached = prune.then(|| module.reached_code());
        // The source module is consumed: its bodies move into the IR instead
        // of being copied.
        let bodies = module.take_bodies();
        let assignments = bodies.assignments.into_iter().map(Into::into).collect();
        let comb_processes = bodies.comb_processes.into_iter().map(Into::into).collect();
        let ff_processes = bodies.ff_processes.into_iter().map(Into::into).collect();
        let mut lowered = ir::Module::new(
            id,
            module.name().to_string(),
            parameters,
            ports,
            signals,
            instances,
            assignments,
            comb_processes,
            ff_processes,
            bodies
                .initial_processes
                .into_iter()
                .map(Into::into)
                .collect(),
            module.locals().to_vec(),
            bodies
                .subroutines
                .into_iter()
                .map(|subroutine| lent.published().publish(subroutine))
                .collect(),
        )
        .with_hierarchical_constants(
            module.enum_literals().clone(),
            module.generated_parameters().clone(),
        )
        .with_interface_scope_names(module.interface_scope_names().to_vec())
        .with_interface_handles(module.interface_handles().to_vec())
        .with_home_handles(module.home_handles().to_vec())
        .with_dpi_imports(module.dpi_imports().to_vec())
        .with_program(module.is_program())
        .with_imported_parameters(imported_parameters)
        .with_declaration_subroutines(module.declaration_subroutines().to_vec());
        if let Some(classes) = module.module_classes() {
            lowered.export_overrides(classes)?;
        }
        if let Some((kept, dropped)) = &reached {
            lowered = lowered.keeping(kept, dropped);
        }
        modules.push(lowered);
    }

    Ok(ir::Ir::new(modules))
}

#[cfg(test)]
mod tests {
    #[test]
    fn modules_carry_only_the_code_they_reach() {
        // `Top` runs `C::used`, which calls `C::helper`; nothing calls
        // `C::unused`, which is left out with its local. `f` and `t`, which
        // nothing in `Top` calls either, stay: other modules may call them
        // through hierarchical names, and name their locals.
        let source = "module Top;
                class C;
                    function int helper(); return 3; endfunction
                    function int used(); return helper() + 1; endfunction
                    function int unused(); int dropped_local; dropped_local = 5; return dropped_local; endfunction
                endclass
                function automatic int f(); int kept_local; kept_local = 2; return kept_local; endfunction
                task t(); endtask
                int x;
                initial begin C c = new; x = c.used(); end
            endmodule";
        let ir = crate::analyze_source(source, std::path::Path::new("reached.sv"))
            .expect("the source analyzes");
        let top = ir
            .modules()
            .iter()
            .find(|module| module.name() == "Top")
            .expect("`Top`");
        let names: Vec<&str> = top
            .subroutines()
            .iter()
            .map(|subroutine| subroutine.name.as_str())
            .collect();
        let has = |suffix: &str| names.iter().any(|name| name.ends_with(suffix));
        assert!(
            has("used") && has("helper") && has("f") && has("t"),
            "{names:?}"
        );
        assert!(!has("unused"), "{names:?}");
        let unused = top
            .pruned_subroutines()
            .iter()
            .find(|name| name.ends_with("unused"))
            .expect("`C::unused` is pruned");
        assert!(top.pruned(unused));
        let locals: Vec<&str> = top
            .locals()
            .iter()
            .map(|local| local.source_name.as_str())
            .collect();
        assert!(locals.contains(&"kept_local"), "{locals:?}");
        assert!(!locals.contains(&"dropped_local"), "{locals:?}");
        assert!(
            top.pruned_locals()
                .iter()
                .any(|name| top.pruned_local(name) && name.contains("dropped_local"))
        );
    }
}
